//! Async IPC client for communicating with the Vector daemon.

use std::path::{Path, PathBuf};

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
#[cfg(not(unix))]
use tokio::net::TcpStream;
#[cfg(unix)]
use tokio::net::UnixStream;

#[cfg(not(unix))]
use crate::protocol::resolve_tcp_addr;
use crate::protocol::{DaemonCommand, DaemonRequest, DaemonResponse, DEFAULT_SOCKET_PATH};
use crate::server::DaemonError;

/// Client that sends requests to the Vector daemon over a Unix domain socket
/// (or loopback TCP on non-Unix platforms).
#[derive(Debug, Clone)]
pub struct DaemonClient {
    socket_path: PathBuf,
}

impl Default for DaemonClient {
    fn default() -> Self {
        Self::new(DEFAULT_SOCKET_PATH)
    }
}

impl DaemonClient {
    /// Create a client targeting the given Unix socket path.
    pub fn new(socket_path: impl Into<PathBuf>) -> Self {
        Self {
            socket_path: socket_path.into(),
        }
    }

    /// Return the configured Unix socket path.
    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }

    /// Send a single [`DaemonRequest`] over the daemon IPC transport and read its [`DaemonResponse`].
    pub async fn send_request(
        &self,
        request: &DaemonRequest,
    ) -> Result<DaemonResponse, DaemonError> {
        #[cfg(unix)]
        let stream = UnixStream::connect(&self.socket_path).await?;
        #[cfg(not(unix))]
        let stream = {
            let addr = resolve_tcp_addr(&self.socket_path.to_string_lossy());
            TcpStream::connect(addr).await?
        };
        let (reader, mut writer) = stream.into_split();

        let encoded = request.to_json_line()?;
        writer.write_all(encoded.as_bytes()).await?;
        writer.write_all(b"\n").await?;
        writer.flush().await?;

        let mut reader = BufReader::new(reader);
        let mut line = String::new();
        let bytes = reader.read_line(&mut line).await?;
        if bytes == 0 {
            return Err(DaemonError::UnexpectedEof);
        }

        let response = DaemonResponse::from_json_line(&line)?;
        Ok(response)
    }

    /// Convenience helper that wraps a [`DaemonCommand`] in a new [`DaemonRequest`].
    pub async fn send(&self, command: DaemonCommand) -> Result<DaemonResponse, DaemonError> {
        let request = DaemonRequest::new(command);
        self.send_request(&request).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::server::run_server_with_default_state;
    #[cfg(unix)]
    use std::time::Duration;
    #[cfg(unix)]
    use uuid::Uuid;

    #[test]
    fn default_client_uses_default_socket_path() {
        let client = DaemonClient::default();
        assert_eq!(client.socket_path(), Path::new(DEFAULT_SOCKET_PATH));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn client_server_round_trip_and_shutdown() -> Result<(), Box<dyn std::error::Error>> {
        let id = Uuid::new_v4().simple().to_string();
        let sock = std::path::PathBuf::from(format!("/tmp/vd-{}.sock", &id[..12]));
        let server_sock = sock.clone();

        let server_task =
            tokio::spawn(async move { run_server_with_default_state(server_sock).await });

        // Wait briefly for the listener socket to bind.
        for _ in 0..40 {
            if sock.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }

        let client = DaemonClient::new(&sock);
        let ping = client.send(DaemonCommand::Ping).await?;
        assert!(ping.ok);

        let open = client
            .send(DaemonCommand::Open {
                url: "https://example.org".to_string(),
            })
            .await?;
        assert!(open.ok);

        let shutdown = client.send(DaemonCommand::Shutdown).await?;
        assert!(shutdown.ok);

        let server_res = server_task.await?;
        assert!(server_res.is_ok());

        Ok(())
    }
}
