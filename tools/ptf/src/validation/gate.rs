//! One loopback endpoint per child. A tournament can be probed with HEAD or
//! directly with a WebSocket upgrade. Both must see the same admission state.
use crate::{Result, bot::Connection, err};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{
        handshake::server::{Request, create_response, write_response},
        http::{Method, StatusCode},
        protocol::{Role, WebSocketConfig},
    },
};
use zeroize::Zeroizing;

pub struct Gate {
    listener: TcpListener,
    path: String,
    pub id: String,
    pub connection: Connection,
}

pub struct Peer {
    pub socket: WebSocketStream<TcpStream>,
    pub breaks: bool,
    pub metrics: bool,
}

impl Gate {
    pub async fn bind(tournament: bool) -> Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        // Match the shape of the public URLs, team IDs and credentials so
        // controllers that validate those settings can use the normal path.
        let (group, role, team) = if tournament {
            ("tournaments", "tournament", "team-731684fa7d09c4f283ad8561")
        } else {
            ("matches", "controller", "284169")
        };
        let id = random_hex::<16>()?;
        let path = format!("/ws/v2/{group}/{id}/controller");
        let connection = Connection {
            url: format!("ws://{}{path}", listener.local_addr()?),
            credential: Zeroizing::new(random_hex::<32>()?),
            team_id: team.into(),
            team_name: "Test team".into(),
            role,
        };
        Ok(Self {
            listener,
            path,
            id,
            connection,
        })
    }

    pub async fn admit(&self) -> Result<Peer> {
        loop {
            if let Some(peer) = self.request(204).await? {
                return Ok(peer);
            }
        }
    }

    pub async fn reject(&self, status: u16) -> Result<()> {
        self.request(status).await?;
        Ok(())
    }

    async fn request(&self, status: u16) -> Result<Option<Peer>> {
        let (mut stream, _) = self.listener.accept().await?;
        stream.set_nodelay(true)?;
        let request = read_request(&mut stream).await?;
        let headers = request.headers();
        let single_header = |name| {
            let mut values = headers.get_all(name).iter();
            let first = values.next()?.to_str().ok()?;
            values.next().is_none().then_some(first)
        };
        let credential = single_header("x-ptf-controller-credential");
        let team = single_header("x-ptf-team-id")
            .map(|v| percent_encoding::percent_decode_str(v).decode_utf8_lossy());
        if request.uri().path() != self.path
            || !matches!(*request.method(), Method::HEAD | Method::GET)
        {
            return Err(err("Use the controller URL supplied in PTF_URL."));
        }
        let authenticated = credential == Some(self.connection.credential.as_str())
            && team.as_deref() == Some(&self.connection.team_id);
        if status != 204 || !authenticated || request.method() == Method::HEAD {
            let code = if authenticated {
                StatusCode::from_u16(status)?
            } else {
                StatusCode::UNAUTHORIZED
            };
            respond(&mut stream, code, request.method()).await?;
            if !authenticated {
                return Err(err(
                    "Supply the current X-PTF-Controller-Credential and X-PTF-Team-Id headers.",
                ));
            }
            return Ok(None);
        }
        let mut response =
            create_response(&request).map_err(|_| err("Invalid WebSocket upgrade."))?;
        let breaks = headers
            .get("sec-websocket-protocol")
            .and_then(|p| p.to_str().ok())
            .is_some_and(|p| p.split(',').any(|v| v.trim() == "ptf-score-break-v2"));
        if breaks {
            response
                .headers_mut()
                .insert("sec-websocket-protocol", "ptf-score-break-v2".parse()?);
        }
        let metrics = request
            .uri()
            .query()
            .is_some_and(|q| q.split('&').any(|v| v == "connectionMetrics=1"));
        let mut bytes = Vec::new();
        write_response(&mut bytes, &response)?;
        stream.write_all(&bytes).await?;
        let config = WebSocketConfig::default()
            .max_message_size(Some(128 * 1024))
            .max_frame_size(Some(128 * 1024));
        let socket = WebSocketStream::from_raw_socket(stream, Role::Server, Some(config)).await;
        Ok(Some(Peer {
            socket,
            breaks,
            metrics,
        }))
    }
}

fn random_hex<const N: usize>() -> Result<String> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| err("Could not generate local test settings"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

async fn respond(stream: &mut TcpStream, status: StatusCode, method: &Method) -> Result<()> {
    let (code, message) = match status {
        StatusCode::NO_CONTENT => {
            stream
                .write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n")
                .await?;
            return Ok(());
        }
        StatusCode::UNAUTHORIZED => (
            "controller_auth_required",
            "Supply a valid controller credential for this arena and team.",
        ),
        StatusCode::CONFLICT => (
            "waiting_for_fixture",
            "Reconnect when your next lobby opens.",
        ),
        StatusCode::GONE => ("tournament_finished", "Your tournament run is complete."),
        StatusCode::SERVICE_UNAVAILABLE => {
            ("handshake_capacity", "too many pending controller joins")
        }
        _ => return Err(err("Unexpected test response status.")),
    };
    let body = serde_json::json!({ "code": code, "message": message }).to_string();
    let retry = if status == StatusCode::SERVICE_UNAVAILABLE {
        "Retry-After: 5\r\n"
    } else {
        ""
    };
    let length = body.len();
    let content = if method == Method::HEAD { "" } else { &body };
    stream.write_all(format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\n{retry}Content-Type: application/json\r\nContent-Length: {length}\r\n\r\n{content}"
    ).as_bytes()).await?;
    Ok(())
}

// Read only the bounded initial HTTP request. Clients must wait for the
// upgrade response before sending WebSocket data.
async fn read_request(stream: &mut TcpStream) -> Result<Request> {
    let mut buffer = vec![0; 16384];
    let mut n = 0;
    loop {
        let count = stream.read(&mut buffer[n..]).await?;
        if count == 0 {
            return Err(err("Incomplete or oversized HTTP handshake."));
        }
        n += count;
        let mut headers = [httparse::EMPTY_HEADER; 64];
        let mut request = httparse::Request::new(&mut headers);
        let httparse::Status::Complete(size) = request.parse(&buffer[..n])? else {
            continue;
        };
        if size != n {
            return Err(err("Wait for the WebSocket upgrade before joining."));
        }
        let mut builder = Request::builder()
            .method(request.method.unwrap_or_default())
            .uri(request.path.unwrap_or_default());
        for h in request.headers {
            builder = builder.header(h.name, h.value);
        }
        return Ok(builder.body(())?);
    }
}
