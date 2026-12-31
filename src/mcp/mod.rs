//! The stdio process handles MCP framing only. Credentials and driver clients stay in OCE.
mod ddl;
mod fields;
pub mod install;
mod mongo;
mod native;
mod permissions;
use permissions::Policy;
pub use permissions::{Group, Permissions};
mod protocol;
pub(crate) mod query;
mod write;
use crate::config::{self, Engine::*, Profile};
use anyhow::{Result, bail, ensure};
pub use protocol::stdio;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    runtime::Runtime,
    sync::oneshot,
    time::timeout,
};
const MAX_INPUT: usize = 65536;
const MAX_OUTPUT: usize = 512 * 1024;
#[cfg(target_os = "macos")]
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
#[cfg(target_os = "macos")]
use tokio::net::UnixListener;
#[cfg(target_os = "windows")]
mod pipe;
#[cfg(target_os = "macos")]
fn path() -> std::path::PathBuf {
    config::file()
        .parent()
        .unwrap()
        .with_file_name("OCE-mcp.sock")
}
type Answer = oneshot::Sender<Result<Value>>;
struct Share {
    id: String,
    info: Value,
    send: tokio::sync::mpsc::Sender<(Value, Answer)>,
    task: tokio::task::JoinHandle<()>,
}
impl Drop for Share {
    fn drop(&mut self) {
        self.task.abort()
    }
}
type Registry = Arc<Mutex<HashMap<String, Share>>>;
#[derive(Default)]
pub struct Bridge {
    policy: Policy,
    registry: Registry,
    server: Option<tokio::task::JoinHandle<()>>,
}
impl Drop for Bridge {
    fn drop(&mut self) {
        self.stop()
    }
}
impl Bridge {
    pub fn enabled(&self, id: &str) -> bool {
        self.registry
            .lock()
            .unwrap()
            .get(id)
            .is_some_and(|share| !share.send.is_closed())
    }
    // A dropped database stays blocked until the desktop refreshes its catalog.
    pub fn registered(&self, id: &str) -> bool {
        self.registry.lock().unwrap().contains_key(id)
    }
    pub fn revoke(&mut self, id: &str) {
        let mut map = self.registry.lock().unwrap();
        map.remove(id);
        if map.is_empty() {
            drop(map);
            self.stop()
        }
    }
    pub fn stop(&mut self) {
        self.registry.lock().unwrap().clear();
        if let Some(task) = self.server.take() {
            task.abort();
            #[cfg(target_os = "macos")]
            let _ = fs::remove_file(path());
        }
    }
    pub fn enable(
        &mut self,
        rt: &Runtime,
        p: &Profile,
        objects: &[(String, String)],
    ) -> Result<()> {
        ensure!(!p.db.is_empty(), "请先选择数据库");
        let mut random = [0; 12];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut random)
            .map_err(|_| anyhow::anyhow!("无法生成会话 ID"))?;
        let id = random
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        if self.server.is_none() {
            let _enter = rt.enter();
            let registry = self.registry.clone();
            let policy = self.policy.clone();
            #[cfg(target_os = "macos")]
            let listener = {
                let addr = path();
                if let Ok(meta) = fs::symlink_metadata(&addr) {
                    ensure!(meta.file_type().is_socket(), "MCP 地址已占用");
                    match std::os::unix::net::UnixStream::connect(&addr) {
                        Err(e) if e.kind() == std::io::ErrorKind::ConnectionRefused => {
                            fs::remove_file(&addr)?
                        }
                        _ => bail!("另一个 OCE 实例已启用 MCP"),
                    }
                }
                let listener = UnixListener::bind(&addr)?;
                fs::set_permissions(&addr, fs::Permissions::from_mode(0o600))?;
                listener
            };
            #[cfg(target_os = "windows")]
            let mut listener = pipe::Listener::bind()?;
            self.server = Some(rt.spawn(async move {
                let permits = Arc::new(tokio::sync::Semaphore::new(8));
                loop {
                    #[cfg(target_os = "macos")]
                    let stream = {
                        let Ok((stream, _)) = listener.accept().await else {
                            break;
                        };
                        if stream.peer_cred().map(|c| c.uid()).ok()
                            != Some(unsafe { libc::geteuid() })
                        {
                            continue;
                        }
                        stream
                    };
                    #[cfg(target_os = "windows")]
                    let Ok(stream) = listener.accept().await else {
                        break;
                    };
                    let Ok(slot) = permits.clone().try_acquire_owned() else {
                        continue;
                    };
                    let registry = registry.clone();
                    let policy = policy.clone();
                    tokio::spawn(async move {
                        let _slot = slot;
                        let _ =
                            timeout(Duration::from_secs(15), serve(stream, registry, policy)).await;
                    });
                }
            }));
        }
        let info = json!({"alias":format!("{}/{}",p.name,p.db),"connection":id,"name":p.name,"engine":p.engine.title(),"database":p.db});
        let (send, mut recv) = tokio::sync::mpsc::channel::<(Value, Answer)>(1);
        let key = p.id.clone();
        let p = p.clone();
        let objects = objects.to_vec();
        // One worker owns the driver per grant. Aborting it drops pending reads and the pool.
        let policy = self.policy.clone();
        let task = rt.spawn(async move {
            let mut worker = Worker {
                policy,
                p,
                objects,
                driver: None,
                fields: Default::default(),
            };
            while let Some((args, mut reply)) = recv.recv().await {
                let result = tokio::select! {
                    _ = reply.closed() => { worker.driver = None; continue },
                    r = timeout(Duration::from_secs(12), worker.dispatch(args)) =>
                        r.unwrap_or_else(|_| {
                            worker.driver=None;
                            Err(anyhow::anyhow!("请求超过 12 秒。写入可能已执行，请核实后再重试"))
                        }),
                };
                if worker.p.db.is_empty() {
                    recv.close();
                    let _ = reply.send(result);
                    break;
                }
                let _ = reply.send(result);
            }
        });
        self.registry.lock().unwrap().insert(
            key,
            Share {
                id,
                info,
                send,
                task,
            },
        );
        Ok(())
    }
}
struct Worker {
    policy: Policy,
    p: Profile,
    objects: Vec<(String, String)>,
    driver: Option<query::Client>,
    fields: fields::Cache,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Describe {
    table: String,
    #[serde(default)]
    schema: String,
    #[serde(default)]
    refresh: bool,
}
impl Worker {
    async fn dispatch(&mut self, mut args: Value) -> Result<Value> {
        let name = args["name"].as_str().unwrap_or_default().to_owned();
        self.policy.check(&name)?;
        let a = args["arguments"]
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("缺少参数"))?;
        a.remove("connection");
        if name == "oce_mongo" {
            return self.native_mongo(args["arguments"].take()).await;
        }
        if name == "oce_sql" {
            return self.native_sql(args["arguments"].take()).await;
        }
        if name == "oce_ddl" {
            return self.ddl(args["arguments"].take()).await;
        }
        if matches!(
            name.as_str(),
            "oce_insert"
                | "oce_update"
                | "oce_delete"
                | "oce_insert_many"
                | "oce_update_many"
                | "oce_delete_many"
        ) {
            return self.write(&name, args["arguments"].take()).await;
        }
        if matches!(name.as_str(), "oce_favorites" | "oce_run_favorite") {
            let params = crate::favorites::shared(&self.p, &name, a)?;
            if name == "oce_favorites" {
                return Ok(params);
            }
            self.policy.check(&name)?;
            return self.run(params).await;
        }
        if name == "oce_tables" {
            let search = a
                .get("search")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            let offset = a.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
            ensure!(offset <= 1000000, "offset 最多 1000000");
            let tables: Vec<_> = self
                .objects
                .iter()
                .filter(|(_, t)| search.is_empty() || t.to_lowercase().contains(&search))
                .skip(offset)
                .take(101)
                .map(|(s, t)| json!({"schema":s,"table":t}))
                .collect();
            let next = (tables.len() > 100).then_some(offset + 100);
            return Ok(json!({"tables": &tables[..tables.len().min(100)], "next_offset": next}));
        }
        if name == "oce_describe" {
            let mut d: Describe = serde_json::from_value(args["arguments"].take())
                .map_err(|_| anyhow::anyhow!("字段请求参数无效"))?;
            self.resolve(&mut d.schema, &d.table)?;
            return self
                .fields
                .describe(&self.p, d.schema, d.table, d.refresh, &mut self.driver)
                .await;
        }
        if name == "oce_batch" {
            ensure!(a.len() == 1, "仅接受 queries");
            let Value::Array(queries) = a.remove("queries").unwrap_or_default() else {
                bail!("queries 应为数组")
            };
            ensure!((1..=8).contains(&queries.len()), "每批 1 到 8 条查询");
            let mut results = Vec::new();
            let mut remaining = MAX_OUTPUT - 1024;
            for params in queries {
                self.policy.check(&name)?;
                let value = match self.run(params).await {
                    Ok(v) => v,
                    Err(e) => json!({"error":e.to_string()}),
                };
                let bytes = serde_json::to_vec(&value)?.len();
                if bytes > remaining {
                    results.push(json!({"error":"结果超出批次容量，请减少字段或条数"}))
                } else {
                    remaining -= bytes;
                    results.push(value)
                }
            }
            return Ok(json!({"results":results}));
        }
        ensure!(name == "oce_query", "未知工具");
        self.run(args["arguments"].take()).await
    }
    fn default_schema(&self) -> &str {
        match self.p.engine {
            Postgres => "public",
            ClickHouse => &self.p.db,
            _ => "",
        }
    }
    fn resolve(&self, schema: &mut String, table: &str) -> Result<()> {
        if schema.is_empty() {
            *schema = self.default_schema().into();
        }
        ensure!(
            self.objects.iter().any(|(s, t)| s == schema && t == table),
            "表不在当前库目录，请用 oce_tables 核对名称和 schema"
        );
        Ok(())
    }
    async fn run(&mut self, params: Value) -> Result<Value> {
        let mut q: query::Query =
            serde_json::from_value(params).map_err(|_| anyhow::anyhow!("查询参数无效"))?;
        self.resolve(&mut q.schema, &q.table)?;
        let start = std::time::Instant::now();
        let warm = self.driver.is_some();
        let mut result = query::execute(&self.p, q, &mut self.driver).await?;
        result["elapsed_ms"] = json!(start.elapsed().as_millis());
        result["client_reused"] = json!(warm);
        Ok(result)
    }
}

// Never reinterpret an expired grant ID as a database name.
fn lookup<'a>(map: &'a HashMap<String, Share>, key: &str) -> Result<&'a Share> {
    ensure!(!key.is_empty(), "缺少 connection");
    let is_id = key.len() == 24 && key.bytes().all(|b| b.is_ascii_hexdigit());
    let mut matches = map.values().filter(|e| !e.send.is_closed()).filter(|e| {
        e.id == key || (!is_id && (e.info["alias"] == key || e.info["database"] == key))
    });
    let share = matches
        .next()
        .ok_or_else(|| anyhow::anyhow!("连接未授权或已断开，请重新列出连接"))?;
    ensure!(
        matches.next().is_none(),
        "数据库别名重名，请用 oce_connections 返回的临时 ID"
    );
    Ok(share)
}
async fn call(registry: Registry, args: Value, policy: Policy) -> Result<Value> {
    if args["name"] == "_oce_permissions" {
        return Ok(serde_json::to_value(policy.current())?);
    }
    policy.check(args["name"].as_str().unwrap_or(""))?;
    let (reply, rx) = oneshot::channel();
    {
        let map = registry.lock().unwrap();
        if args["name"] == "oce_connections" {
            return Ok(
                json!({"connections":map.values().filter(|e| !e.send.is_closed()).map(|e|&e.info).collect::<Vec<_>>()}),
            );
        }
        let id = args["arguments"]["connection"].as_str().unwrap_or("");
        let share = lookup(&map, id)?;
        share
            .send
            .try_send((args, reply))
            .map_err(|_| anyhow::anyhow!("连接忙，请稍后重试"))?;
    }
    rx.await.map_err(|_| anyhow::anyhow!("已取消共享"))?
}
#[cfg(any(target_os = "windows", test))]
// Named pipes cannot half-close like Unix streams. Bound the length before allocating.
async fn read_frame(
    stream: &mut (impl tokio::io::AsyncRead + Unpin),
    limit: usize,
) -> Result<Vec<u8>> {
    let size = stream.read_u32().await? as usize;
    ensure!(size <= limit, "MCP 消息过大");
    let mut data = vec![0; size];
    stream.read_exact(&mut data).await?;
    Ok(data)
}

async fn serve(
    mut stream: impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
    registry: Registry,
    policy: Policy,
) -> Result<()> {
    #[cfg(target_os = "windows")]
    let buf = read_frame(&mut stream, MAX_INPUT).await?;
    #[cfg(target_os = "macos")]
    let mut buf = Vec::new();
    #[cfg(target_os = "macos")]
    (&mut stream)
        .take(MAX_INPUT as u64 + 1)
        .read_to_end(&mut buf)
        .await?;
    ensure!(buf.len() <= MAX_INPUT, "请求过大");
    let result = match call(registry, serde_json::from_slice(&buf)?, policy).await {
        Ok(v) => json!({"value":v}),
        Err(e) => json!({"error":e.to_string()}),
    };
    let data = serde_json::to_vec(&result)?;
    let payload = if data.len() > MAX_OUTPUT {
        r#"{"error":"结果超过 512 KiB，请减少字段或条数"}"#.as_bytes()
    } else {
        &data
    };
    #[cfg(target_os = "windows")]
    stream.write_u32(payload.len() as u32).await?;
    stream.write_all(payload).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn pipe_frames_check_bounds_and_truncation() -> Result<()> {
        for (size, bytes, ok) in [
            (4u32, b"data".as_slice(), true),
            (4, b"dat", false),
            (5, b"extra", false),
            (u32::MAX, b"", false),
        ] {
            let input = [size.to_be_bytes().as_slice(), bytes].concat();
            let result = read_frame(&mut input.as_slice(), 4).await;
            assert_eq!(result.is_ok(), ok);
            if ok {
                assert_eq!(result?, bytes);
            }
        }
        Ok(())
    }

    #[tokio::test]
    async fn aliases_resolve_only_unambiguous_live_grants() {
        let mut map = HashMap::new();
        for (name, id) in [("dev", "ab"), ("test", "cd")] {
            let (send, mut recv) = tokio::sync::mpsc::channel(1);
            map.insert(
                name.to_string(),
                Share {
                    id: id.repeat(12),
                    info: json!({"database":"app","alias":format!("{name}/app")}),
                    send,
                    task: tokio::spawn(async move {
                        recv.recv().await;
                    }),
                },
            );
        }
        assert!(lookup(&map, "app").is_err());
        let old = lookup(&map, "dev/app").unwrap().id.clone();
        assert_eq!(lookup(&map, &old).unwrap().id, old);
        map.remove("dev");
        assert!(lookup(&map, "dev/app").is_err());
        assert_eq!(lookup(&map, "app").unwrap().info["alias"], "test/app");
        map.get_mut("test").unwrap().info["database"] = json!(old);
        assert!(lookup(&map, &old).is_err());
    }
}
