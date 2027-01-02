//! Sign-in for desktop apps: OAuth 2.0 with a redirect to 127.0.0.1 and PKCE. The one service with
//! addresses here is Google (developers.google.com/identity/protocols/oauth2/native-app).
//!
//! [`SignIn::start`] gives the address to open in the browser and [`SignIn::wait`] takes the answer.
//! The refresh token it returns is the caller's to keep; a [`Session`] trades it for access tokens.
//!
//! Google's client id and secret are built in from `GOOGLE_CLIENT_ID` and `GOOGLE_CLIENT_SECRET`.
//! Without them [`Config::from_build`] answers [`Error::NotAvailable`]. No error or `Debug` text
//! holds a client secret, code or token.

use std::fmt;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD};
use percent_encoding::{NON_ALPHANUMERIC, percent_decode_str, utf8_percent_encode};
use sha2::{Digest, Sha256};

use crate::app::Service;

/// What the browser shows once the person is done there. The words are plain text.
#[derive(Clone, Debug, Default)]
pub struct Page {
    /// The app's icon, as SVG.
    pub icon: &'static str,
    pub signed_in: Words,
    pub denied: Words,
    /// The service did not finish the sign-in.
    pub failed: Words,
}

#[derive(Clone, Debug, Default)]
pub struct Words {
    pub title: String,
    pub text: String,
}

impl Page {
    fn html<T>(&self, outcome: &Result<T>) -> String {
        const CHECK: &str = "M5.5 10.5l3 3 6-7";
        const CROSS: &str = "M6.5 6.5l7 7M13.5 6.5l-7 7";
        let (words, state, mark) = match outcome {
            Ok(_) => (&self.signed_in, "good", CHECK),
            Err(Error::Denied) => (&self.denied, "bad", CROSS),
            Err(_) => (&self.failed, "bad", CROSS),
        };
        let plain = |s: &str| {
            s.replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        include_str!("page.html")
            .replace("{icon}", &STANDARD.encode(self.icon))
            .replace("{state}", state)
            .replace("{mark}", mark)
            .replace("{title}", &plain(&words.title))
            .replace("{text}", &plain(&words.text))
    }
}

/// An access token is renewed when it has less than this left.
const EARLY: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// This build holds no client id.
    NotAvailable,
    Canceled,
    TimedOut,
    /// The person said no, or left the asked access out.
    Denied,
    /// The service no longer takes the refresh token: the person has to sign in again.
    SignInAgain,
    /// The service cannot be reached.
    Offline(String),
    Other(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotAvailable => f.write_str("sign-in is not available in this build"),
            Error::Canceled => f.write_str("sign-in canceled"),
            Error::TimedOut => f.write_str("sign-in timed out"),
            Error::Denied => f.write_str("access was not given"),
            Error::SignInAgain => f.write_str("sign in again"),
            Error::Offline(why) => write!(f, "offline: {why}"),
            Error::Other(why) => write!(f, "sign-in: {why}"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone)]
pub struct Config {
    client_id: String,
    client_secret: String,
    /// The consent page. Tests point it and `token_url` elsewhere.
    pub auth_url: String,
    pub token_url: String,
}

impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Config")
    }
}

impl Config {
    /// A client registered with Google, at Google's addresses.
    pub fn google(client_id: &str, client_secret: &str) -> Config {
        Config {
            client_id: client_id.into(),
            client_secret: client_secret.into(),
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            token_url: "https://oauth2.googleapis.com/token".into(),
        }
    }

    /// The client this build was made with for `service`.
    pub fn from_build(service: Service) -> Result<Config> {
        let built = match service {
            Service::GoogleDrive => (
                option_env!("GOOGLE_CLIENT_ID"),
                option_env!("GOOGLE_CLIENT_SECRET"),
            ),
            Service::OneDrive | Service::Dropbox | Service::WebDav => (None, None),
        };
        match built {
            (Some(id), Some(secret)) if !id.is_empty() => Ok(Config::google(id, secret)),
            _ => Err(Error::NotAvailable),
        }
    }

    /// One call of the token address.
    fn token(&self, fields: &[(&str, &str)]) -> Result<Token> {
        let client = [
            ("client_id", self.client_id.as_str()),
            ("client_secret", self.client_secret.as_str()),
        ];
        let body: Vec<String> = client
            .iter()
            .chain(fields)
            .map(|(k, v)| format!("{k}={}", encode(v)))
            .collect();
        let agent = crate::net::agent(
            ureq::config::Config::builder()
                .http_status_as_error(false)
                .max_redirects(0)
                .max_redirects_will_error(false)
                .timeout_global(Some(Duration::from_secs(30)))
                .tls_config(
                    ureq::tls::TlsConfig::builder()
                        .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                        .build(),
                )
                .build(),
        );
        let mut resp = agent
            .post(&self.token_url)
            .header("Content-Type", "application/x-www-form-urlencoded")
            .send(body.join("&"))
            .map_err(|e| match e {
                ureq::Error::Io(_)
                | ureq::Error::Timeout(_)
                | ureq::Error::HostNotFound
                | ureq::Error::ConnectionFailed => Error::Offline(e.to_string()),
                _ => Error::Other("the request failed".into()),
            })?;
        let status = resp.status().as_u16();
        let text = resp
            .body_mut()
            .read_to_string()
            .map_err(|e| Error::Offline(e.to_string()))?;
        let json: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let field = |k: &str| json.get(k).and_then(|v| v.as_str()).map(str::to_string);
        if status != 200 {
            return Err(match (status, field("error").as_deref()) {
                (_, Some("invalid_grant")) => Error::SignInAgain,
                (429 | 500..=599, _) => Error::Offline(format!("token {status}")),
                _ => Error::Other(format!("token {status}")),
            });
        }
        let Some(access) = field("access_token") else {
            return Err(Error::Other("no access token".into()));
        };
        let left = json.get("expires_in").and_then(|v| v.as_u64());
        Ok(Token {
            access,
            refresh: field("refresh_token"),
            scope: field("scope"),
            expires: Instant::now() + Duration::from_secs(left.unwrap_or(3600)),
        })
    }
}

struct Token {
    access: String,
    refresh: Option<String>,
    scope: Option<String>,
    expires: Instant,
}

fn encode(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()
}

/// 32 random bytes as 43 URL-safe characters.
fn random() -> Result<String> {
    let mut bytes = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| Error::Other(e.to_string()))?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

/// A sign-in waiting for the browser's answer.
pub struct SignIn {
    config: Config,
    scope: String,
    listener: TcpListener,
    redirect: String,
    state: String,
    verifier: String,
}

impl SignIn {
    pub fn start(config: &Config, scope: &str) -> Result<SignIn> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .and_then(|l| l.set_nonblocking(true).map(|()| l))
            .map_err(|e| Error::Other(e.to_string()))?;
        let port = listener
            .local_addr()
            .map_err(|e| Error::Other(e.to_string()))?
            .port();
        Ok(SignIn {
            config: config.clone(),
            scope: scope.into(),
            listener,
            redirect: format!("http://127.0.0.1:{port}"),
            state: random()?,
            verifier: random()?,
        })
    }

    /// The address to open in the browser. It asks which account to use, also when only one is
    /// signed in.
    pub fn url(&self) -> String {
        let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(self.verifier.as_bytes()));
        format!(
            "{}?response_type=code&client_id={}&redirect_uri={}&scope={}&state={}\
             &code_challenge={challenge}&code_challenge_method=S256&prompt=select_account",
            self.config.auth_url,
            encode(&self.config.client_id),
            encode(&self.redirect),
            encode(&self.scope),
            self.state,
        )
    }

    /// Waits for the browser to come back, trades the code for tokens, and shows how it went.
    /// A request without this sign-in's `state` is refused and the wait goes on.
    pub fn wait(self, page: &Page, timeout: Duration, cancel: &AtomicBool) -> Result<Session> {
        let until = Instant::now() + timeout;
        let (mut stream, code) = loop {
            if cancel.load(Ordering::SeqCst) {
                return Err(Error::Canceled);
            }
            if Instant::now() >= until {
                return Err(Error::TimedOut);
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(answer) = self.answer(stream) {
                        break answer;
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(50)),
            }
        };
        let outcome = code.and_then(|code| self.trade(&code));
        reply(&mut stream, "200 OK", &page.html(&outcome));
        outcome
    }

    fn trade(self, code: &str) -> Result<Session> {
        let t = self.config.token(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", &self.verifier),
            ("redirect_uri", &self.redirect),
        ])?;
        // A person can leave a scope out on the consent page.
        if let Some(given) = &t.scope
            && !self
                .scope
                .split_whitespace()
                .all(|s| given.split_whitespace().any(|g| g == s))
        {
            return Err(Error::Denied);
        }
        let Some(refresh) = t.refresh else {
            return Err(Error::Other("no refresh token".into()));
        };
        Ok(Session {
            config: self.config,
            refresh,
            access: Some((t.access, t.expires)),
            renewed: None,
        })
    }

    /// Reads one request. `Some` when it is this sign-in's answer: the code, or why there is none,
    /// with the connection that waits for a page.
    fn answer(&self, mut stream: TcpStream) -> Option<(TcpStream, Result<String>)> {
        stream.set_nonblocking(false).ok()?;
        stream.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
        let mut reader = BufReader::new(Read::by_ref(&mut stream).take(16 * 1024));
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let mut header = String::new();
        while reader.read_line(&mut header).ok()? > 2 {
            header.clear();
        }
        let query = line
            .split_whitespace()
            .nth(1)
            .and_then(|t| t.split_once('?'));
        let param = |name: &str| {
            query?.1.split('&').find_map(|p| {
                let (k, v) = p.split_once('=')?;
                (k == name).then(|| percent_decode_str(v).decode_utf8_lossy().into_owned())
            })
        };
        if param("state").as_deref() != Some(self.state.as_str()) {
            reply(&mut stream, "400 Bad Request", "");
            return None;
        }
        let answer = match (param("code"), param("error")) {
            (Some(code), None) => Ok(code),
            _ => Err(Error::Denied),
        };
        Some((stream, answer))
    }
}

fn reply(stream: &mut TcpStream, status: &str, body: &str) {
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    );
}

/// Hears a refresh token the service replaced, as soon as it did.
pub(crate) type Renewed = Box<dyn Fn(&str) + Send>;

/// A signed-in account.
pub struct Session {
    config: Config,
    refresh: String,
    access: Option<(String, Instant)>,
    renewed: Option<Renewed>,
}

impl fmt::Debug for Session {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Session")
    }
}

impl Session {
    pub fn new(config: Config, refresh_token: &str) -> Session {
        Session {
            config,
            refresh: refresh_token.into(),
            access: None,
            renewed: None,
        }
    }

    /// Calls `keep` with each new refresh token as soon as the service has sent it.
    pub fn on_renewed(&mut self, keep: impl Fn(&str) + Send + 'static) {
        self.renewed = Some(Box::new(keep));
    }

    /// The token to keep in the keyring. It can change when an access token is renewed.
    pub fn refresh_token(&self) -> &str {
        &self.refresh
    }

    /// A token for the `Authorization` header, renewed before it runs out.
    pub fn access_token(&mut self) -> Result<String> {
        if let Some((token, expires)) = &self.access
            && expires.saturating_duration_since(Instant::now()) > EARLY
        {
            return Ok(token.clone());
        }
        let t = self.config.token(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", &self.refresh),
        ])?;
        if let Some(r) = t.refresh
            && r != self.refresh
        {
            self.refresh = r;
            if let Some(renewed) = &self.renewed {
                renewed(&self.refresh);
            }
        }
        self.access = Some((t.access.clone(), t.expires));
        Ok(t.access)
    }

    /// Drops the access token, after a service answered it with 401.
    pub fn expire(&mut self) {
        self.access = None;
    }
}

/// A signed-in account held in more than one place: the service's client uses it, and whoever
/// keeps the token reads it from here. Clones are the same account.
#[derive(Clone, Debug)]
pub struct Handle(Arc<Mutex<Session>>);

impl From<Session> for Handle {
    fn from(session: Session) -> Handle {
        Handle(Arc::new(Mutex::new(session)))
    }
}

impl Handle {
    fn session(&self) -> MutexGuard<'_, Session> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// [`Session::refresh_token`].
    pub fn refresh_token(&self) -> String {
        self.session().refresh.clone()
    }

    /// [`Session::access_token`].
    pub fn access_token(&self) -> Result<String> {
        self.session().access_token()
    }

    /// [`Session::expire`].
    pub fn expire(&self) {
        self.session().expire();
    }
}
