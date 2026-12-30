use super::*;
use crate::windows;
use tokio::net::windows::named_pipe::{ClientOptions, NamedPipeServer};

pub(super) struct Listener {
    name: String,
    pending: NamedPipeServer,
}
impl Listener {
    pub fn bind() -> Result<Self> {
        let name = windows::pipe_name()?;
        let pending = windows::server(&name, true)?;
        Ok(Self { name, pending })
    }
    pub async fn accept(&mut self) -> Result<NamedPipeServer> {
        self.pending.connect().await?;
        let next = windows::server(&self.name, false)?;
        Ok(std::mem::replace(&mut self.pending, next))
    }
}

pub(super) fn exchange(args: &Value) -> Result<Vec<u8>> {
    let name = windows::pipe_name()?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let pipe = timeout(Duration::from_secs(2), async {
            loop {
                match ClientOptions::new().open(&name) {
                    Err(e) if e.raw_os_error() == Some(231) => {
                        tokio::time::sleep(Duration::from_millis(20)).await
                    }
                    other => break other,
                }
            }
        })
        .await?;
        if args["name"] == "oce_connections"
            && pipe
                .as_ref()
                .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            return Ok(serde_json::to_vec(&protocol::disconnected())?);
        }
        let mut pipe = pipe?;
        windows::verify_server(&pipe)?;
        let data = serde_json::to_vec(args)?;
        ensure!(data.len() <= MAX_INPUT, "请求过大");
        timeout(Duration::from_secs(2), async {
            pipe.write_u32(data.len() as u32).await?;
            pipe.write_all(&data).await
        })
        .await??;
        timeout(Duration::from_secs(16), read_frame(&mut pipe, MAX_OUTPUT)).await?
    })
}

#[tokio::test]
async fn exclusive_local_pipe_preserves_permissions() -> Result<()> {
    let mut listener = Listener::bind()?;
    assert!(Listener::bind().is_err());
    // A granted tool must still resolve its database through the live registry.
    let grants = Permissions {
        query: false,
        batch: false,
        insert: true,
        update: true,
        delete: true,
        ..Default::default()
    };
    for name in [
        "oce_delete",
        "oce_insert_many",
        "oce_update_many",
        "oce_delete_many",
    ] {
        for (permissions, expected) in [
            (Permissions::default(), "此操作未授权"),
            (grants, "连接未授权或已断开"),
        ] {
            let client = tokio::task::spawn_blocking(move || {
                exchange(&json!({"name":name,"arguments":{"connection":"missing"}}))
            });
            let pipe = timeout(Duration::from_secs(5), listener.accept()).await??;
            serve(pipe, Registry::default(), Policy::for_tests(permissions)).await?;
            let message: Value = serde_json::from_slice(&client.await??)?;
            assert!(
                message["error"].as_str().unwrap().contains(expected),
                "{name}: {message}"
            );
        }
    }
    Ok(())
}
