//! Pair an ordinary Practice controller with the browser running the simulation.
use super::{Client, Error, HANDSHAKE_TIMEOUT, MAX_MESSAGE_BYTES, Session, SessionRole};
use tokio::{net::TcpListener, time::timeout};
use tokio_tungstenite::{
    MaybeTlsStream, accept_hdr_async_with_config,
    tungstenite::{
        handshake::server::{Request, Response},
        http::StatusCode,
        protocol::WebSocketConfig,
    },
};

/// A loopback listener that admits one browser using its pairing code and trusted origin.
pub struct Listener {
    socket: TcpListener,
    code: String,
    path: String,
    origin: String,
}

impl Listener {
    /// Bind an ephemeral loopback port for the official Local Practice page.
    pub async fn bind() -> Result<Self, Error> {
        Self::for_origin("https://programtheflag.dev").await
    }

    /// Use an explicit trusted page origin for a development installation.
    pub async fn for_origin(origin: &str) -> Result<Self, Error> {
        let socket = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(Error::transport)?;
        let port = socket.local_addr().map_err(Error::transport)?.port();
        let mut secret = [0; 24];
        getrandom::fill(&mut secret).map_err(Error::transport)?;
        let secret: String = secret.iter().map(|b| format!("{b:02x}")).collect();
        Ok(Self {
            socket,
            code: format!("{port}.{secret}"),
            path: format!("/practice/{secret}"),
            origin: origin.into(),
        })
    }

    /// Copy this single-use code into the Local Practice page.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// Wait for a browser to pair and welcome the supplied Practice client into a session.
    // The WebSocket library fixes the handshake callback error type.
    #[allow(clippy::result_large_err)]
    pub async fn accept(self, client: &Client) -> Result<Session, Error> {
        if client.join.role != SessionRole::Practice {
            return Err(Error::InvalidCommand(
                "Local Practice requires a practice client".into(),
            ));
        }
        let config = WebSocketConfig::default()
            .max_message_size(Some(MAX_MESSAGE_BYTES))
            .max_frame_size(Some(MAX_MESSAGE_BYTES));
        loop {
            let (stream, _) = self.socket.accept().await.map_err(Error::transport)?;
            let handshake = accept_hdr_async_with_config(
                MaybeTlsStream::Plain(stream),
                |req: &Request, response: Response| {
                    if req.uri().path_and_query().map(|v| v.as_str()) == Some(self.path.as_str())
                        && req.headers().get("origin").and_then(|v| v.to_str().ok())
                            == Some(self.origin.as_str())
                    {
                        Ok(response)
                    } else {
                        Err(tokio_tungstenite::tungstenite::http::Response::builder()
                            .status(StatusCode::FORBIDDEN)
                            .body(None)
                            .unwrap())
                    }
                },
                Some(config),
            );
            if let Ok(Ok(socket)) = timeout(HANDSHAKE_TIMEOUT, handshake).await {
                let mut join = client.join.clone();
                join.credential = None;
                return timeout(HANDSHAKE_TIMEOUT, client.join_socket(socket, join, true))
                    .await
                    .map_err(|_| Error::transport("timed out waiting for welcome"))?;
            }
        }
    }
}
