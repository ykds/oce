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
    let server = tokio::spawn(async move {
        let pipe = listener.accept().await?;
        serve(
            pipe,
            Registry::default(),
            Policy::for_tests(Permissions::default()),
        )
        .await
    });
    let reply =
        tokio::task::spawn_blocking(|| exchange(&json!({"name":"oce_delete","arguments":{}})))
            .await??;
    server.await??;
    let message: Value = serde_json::from_slice(&reply)?;
    assert!(message["error"].as_str().unwrap().contains("未授权"));
    Ok(())
}
