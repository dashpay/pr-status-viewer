//! The team's service over HTTP: one generic call for every endpoint of
//! the contract, and the change stream.

use std::fmt;
use std::sync::Arc;

use decisions_core::api::{ApiError, DeviceToken, ErrorCode, TYPES, TYPES_HEADER};
use decisions_core::port::{Carries, Endpoint};

use crate::address::ServiceAddress;
use crate::stream::ServiceChanges;
use crate::transport::{HttpRequest, HttpResponse, ReqwestTransport, Transport, TransportError};

/// Why a call to the service failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClientError {
    /// The service answered with its own refusal.
    #[error("{0}")]
    Api(ApiError),
    /// The service did not accept the token: it was revoked, or its owner
    /// is no longer on the list.
    #[error("the decisions service did not accept this device's token")]
    Unauthorized,
    /// The service gave no answer: no connection, no such host, refused,
    /// a connection that closed before the answer began, no answer in
    /// time, or the web server in front of it said it is down. The text
    /// is for a log.
    #[error("the decisions service could not be reached: {0}")]
    Unreachable(String),
    /// Anything else. The text is for a log.
    #[error("the call to the decisions service failed: {0}")]
    Failed(String),
}

impl From<TransportError> for ClientError {
    fn from(error: TransportError) -> Self {
        match error {
            TransportError::Unreachable(text) => ClientError::Unreachable(text),
            TransportError::Other(text) => ClientError::Failed(text),
        }
    }
}

/// The team's service, called with one device's token.
#[derive(Clone)]
pub struct ServiceClient {
    transport: Arc<dyn Transport>,
    address: ServiceAddress,
    token: DeviceToken,
}

impl fmt::Debug for ServiceClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // The token is never shown, not even in part.
        f.debug_struct("ServiceClient")
            .field("address", &self.address.as_str())
            .field("token", &"hidden")
            .finish()
    }
}

/// True for text that can travel as a bearer token: visible ASCII with no
/// spaces. Anything else could not be a token the service made.
fn is_sendable(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_graphic())
}

impl ServiceClient {
    /// A client for the service at `address`, over the real network. The
    /// address has already been checked: see [`ServiceAddress`].
    pub fn new(address: ServiceAddress, token: DeviceToken) -> Result<Self, ClientError> {
        let transport = ReqwestTransport::new().map_err(ClientError::Failed)?;
        Self::with_transport(address, token, Arc::new(transport))
    }

    /// A client over another transport: a stand-in, in tests.
    pub fn with_transport(
        address: ServiceAddress,
        token: DeviceToken,
        transport: Arc<dyn Transport>,
    ) -> Result<Self, ClientError> {
        if !is_sendable(token.expose()) {
            return Err(ClientError::Failed(
                "the token holds characters a token never has".to_owned(),
            ));
        }
        Ok(Self {
            transport,
            address,
            token,
        })
    }

    /// The address the client calls.
    pub fn address(&self) -> &ServiceAddress {
        &self.address
    }

    /// Makes the call `E` for the ids in `path`.
    ///
    /// The request travels as the contract says: the query string of a GET
    /// or DELETE, a JSON body otherwise. The token goes with every call
    /// but the public one. No redirect is followed, and an answer that is
    /// not a success is read as the service's error body when it is one.
    pub async fn call<E: Endpoint>(
        &self,
        path: &E::Path,
        request: &E::Request,
    ) -> Result<E::Response, ClientError> {
        if E::STREAMS {
            return Err(ClientError::Failed(format!(
                "{} answers with a stream; follow it with `changes`",
                E::NAME
            )));
        }
        let mut url = self.address.join(&E::path(path));
        let mut body = None;
        match E::METHOD.carries() {
            Carries::Query => {
                let query = serde_urlencoded::to_string(request).map_err(|error| {
                    ClientError::Failed(format!(
                        "the request of {} could not be written as a query string: {error}",
                        E::NAME
                    ))
                })?;
                if !query.is_empty() {
                    url.push('?');
                    url.push_str(&query);
                }
            }
            Carries::Json => {
                body = Some(serde_json::to_string(request).map_err(|error| {
                    ClientError::Failed(format!(
                        "the request of {} could not be written as JSON: {error}",
                        E::NAME
                    ))
                })?);
            }
        }
        let mut http = HttpRequest::new(E::METHOD, url);
        http.set_header("accept", "application/json");
        if body.is_some() {
            http.set_header("content-type", "application/json");
        }
        http.body = body;
        if !E::PUBLIC {
            self.authorize(&mut http);
        }
        let response = self.transport.send(http).await?;
        read_answer(&response)
    }

    /// Follows the change stream: changes numbered after `after`, or from
    /// now on when it is `None`. The reader reconnects by itself, resuming
    /// after the last change it saw, and ends when it is dropped.
    pub fn changes(&self, after: Option<u64>) -> ServiceChanges {
        ServiceChanges::start(self.clone(), after)
    }

    pub(crate) fn authorize(&self, request: &mut HttpRequest) {
        request.set_header("authorization", format!("Bearer {}", self.token.expose()));
        // Which types of decision this version can read: without it the
        // service answers as if there were no restricted ones.
        request.set_header(TYPES_HEADER, TYPES);
    }

    pub(crate) fn transport(&self) -> &Arc<dyn Transport> {
        &self.transport
    }
}

/// The error for an answer that is not a success.
pub(crate) fn refusal(status: u16, body: &str) -> ClientError {
    let parsed = serde_json::from_str::<ApiError>(body).ok();
    match (status, parsed) {
        (401, _) => ClientError::Unauthorized,
        (_, Some(error)) if error.code == ErrorCode::Unauthorized => ClientError::Unauthorized,
        (_, Some(error)) => ClientError::Api(error),
        // The web server in front of the service answers these while the
        // service itself is down or restarting.
        (502..=504, None) => ClientError::Unreachable(format!(
            "the web server in front of the service answered {status}"
        )),
        (300..=399, None) => ClientError::Failed(format!(
            "the service answered {status}, a redirect, which is never followed"
        )),
        (_, None) => ClientError::Failed(format!("the service answered {status}")),
    }
}

/// Reads an answer as the type the contract says it is.
fn read_answer<T: serde::de::DeserializeOwned>(response: &HttpResponse) -> Result<T, ClientError> {
    if !(200..300).contains(&response.status) {
        return Err(refusal(response.status, &response.body));
    }
    let json = if response.body.trim().is_empty() {
        "{}"
    } else {
        response.body.as_str()
    };
    serde_json::from_str(json).map_err(|error| {
        ClientError::Failed(format!("the service's answer could not be read: {error}"))
    })
}

#[cfg(test)]
mod tests {
    use decisions_core::api::{
        Empty, FindDecisionsQuery, ListDecisionsQuery, ListOrder, StatusFilter, VersionQuery,
        WithdrawRequest,
    };
    use decisions_core::ids::{DecisionId, OptionId};
    use decisions_core::port::{self, Method};
    use decisions_core::status::StatusKind;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::fake::FakeTransport;

    const TOKEN: &str = "dcs_test-token-0123456789";

    fn client(fake: &Arc<FakeTransport>) -> ServiceClient {
        ServiceClient::with_transport(
            ServiceAddress::parse("https://decisions.example.org").unwrap(),
            DeviceToken::new(TOKEN.to_owned()),
            fake.clone(),
        )
        .unwrap()
    }

    fn api_error(code: ErrorCode, message: &str) -> String {
        serde_json::to_string(&ApiError::new(code, message)).unwrap()
    }

    #[tokio::test]
    async fn should_send_a_read_as_a_query_string_with_the_token() {
        let fake = Arc::new(FakeTransport::new());
        fake.on(Method::Get, "/api/v1/decisions", |_| {
            Ok(HttpResponse::new(200, r#"{"items":[],"nextCursor":null}"#))
        });
        let page = client(&fake)
            .call::<port::ListDecisions>(
                &(),
                &ListDecisionsQuery {
                    decider: Some("sam".parse().unwrap()),
                    status: Some(StatusFilter(vec![
                        StatusKind::NeedsYou,
                        StatusKind::Grading,
                    ])),
                    text: Some("which host & why?".to_owned()),
                    order: Some(ListOrder::Recent),
                    limit: Some(5),
                    ..ListDecisionsQuery::default()
                },
            )
            .await
            .unwrap();
        assert!(page.items.is_empty());
        let sent = fake.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].method, Method::Get);
        assert_eq!(
            sent[0].url,
            "https://decisions.example.org/api/v1/decisions?decider=sam&status=needsYou%2Cgrading&text=which+host+%26+why%3F&order=recent&limit=5"
        );
        assert_eq!(sent[0].body, None);
        assert_eq!(
            sent[0].header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
        assert_eq!(sent[0].header("accept"), Some("application/json"));
        assert_eq!(sent[0].header("x-decisions-types"), Some("DSL"));
        assert_eq!(sent[0].header("content-type"), None);
    }

    #[tokio::test]
    async fn should_send_a_change_as_json_and_a_removal_as_a_query_string() {
        let fake = Arc::new(FakeTransport::new());
        let refused = api_error(ErrorCode::NotFound, "There is no decision D-12.");
        let answer = refused.clone();
        fake.on(Method::Post, "/api/v1/decisions/D-12/withdraw", move |_| {
            Ok(HttpResponse::new(404, answer.clone()))
        });
        let answer = refused.clone();
        fake.on(
            Method::Delete,
            "/api/v1/decisions/D-12/options/B",
            move |_| Ok(HttpResponse::new(404, answer.clone())),
        );
        let client = client(&fake);
        let error = client
            .call::<port::Withdraw>(
                &DecisionId::service(12),
                &WithdrawRequest {
                    expected_version: 3,
                    reason: Some("Filed twice.".to_owned()),
                    thread: None,
                },
            )
            .await
            .unwrap_err();
        assert_eq!(
            error,
            ClientError::Api(ApiError::not_found("decision D-12"))
        );
        client
            .call::<port::RemoveOption>(
                &(DecisionId::service(12), OptionId::parse("B").unwrap()),
                &VersionQuery {
                    expected_version: 3,
                },
            )
            .await
            .unwrap_err();
        let sent = fake.sent();
        assert_eq!(sent[0].method, Method::Post);
        assert_eq!(
            sent[0].body.as_deref(),
            Some(r#"{"expectedVersion":3,"reason":"Filed twice."}"#)
        );
        assert_eq!(sent[0].header("content-type"), Some("application/json"));
        assert_eq!(sent[1].method, Method::Delete);
        assert_eq!(
            sent[1].url,
            "https://decisions.example.org/api/v1/decisions/D-12/options/B?expectedVersion=3"
        );
        assert_eq!(sent[1].body, None);
    }

    #[tokio::test]
    async fn should_ask_the_public_call_without_the_token() {
        let fake = Arc::new(FakeTransport::new());
        fake.on(Method::Get, "/api/v1/health", |_| {
            Ok(HttpResponse::new(
                200,
                r#"{"ok":true,"version":"0.1.0","schemaVersion":1}"#,
            ))
        });
        let health = client(&fake)
            .call::<port::Health>(&(), &Empty {})
            .await
            .unwrap();
        assert!(health.ok);
        let sent = fake.sent();
        assert_eq!(sent[0].url, "https://decisions.example.org/api/v1/health");
        assert_eq!(sent[0].header("authorization"), None);
    }

    #[tokio::test]
    async fn should_read_an_empty_answer_as_an_empty_object() {
        let fake = Arc::new(FakeTransport::new());
        fake.on(Method::Delete, "/api/v1/devices/dev_3", |_| {
            Ok(HttpResponse::new(200, ""))
        });
        let answer = client(&fake)
            .call::<port::RevokeDevice>(&"dev_3".parse().unwrap(), &Empty {})
            .await
            .unwrap();
        assert_eq!(answer, Empty {});
    }

    async fn error_for(status: u16, body: &str) -> ClientError {
        let fake = Arc::new(FakeTransport::new());
        let body = body.to_owned();
        fake.on(Method::Get, "/api/v1/me", move |_| {
            Ok(HttpResponse::new(status, body.clone()))
        });
        client(&fake)
            .call::<port::WhoAmI>(&(), &Empty {})
            .await
            .unwrap_err()
    }

    #[tokio::test]
    async fn should_map_every_kind_of_failure() {
        // The service's own refusal, whole.
        let conflict = ApiError {
            current_version: Some(7),
            ..ApiError::new(ErrorCode::VersionConflict, "The decision has changed.")
        };
        assert_eq!(
            error_for(409, &serde_json::to_string(&conflict).unwrap()).await,
            ClientError::Api(conflict)
        );
        let limited = ApiError::rate_limited(30);
        assert_eq!(
            error_for(429, &serde_json::to_string(&limited).unwrap()).await,
            ClientError::Api(limited)
        );
        let down = ApiError::new(
            ErrorCode::Unavailable,
            "The register cannot answer right now.",
        );
        assert_eq!(
            error_for(503, &serde_json::to_string(&down).unwrap()).await,
            ClientError::Api(down)
        );

        // A token that is no longer good: by the status, or by the code.
        assert_eq!(
            error_for(
                401,
                &api_error(ErrorCode::Unauthorized, "Sign in to use the register.")
            )
            .await,
            ClientError::Unauthorized
        );
        assert_eq!(error_for(401, "").await, ClientError::Unauthorized);
        assert_eq!(
            error_for(403, &api_error(ErrorCode::Unauthorized, "No.")).await,
            ClientError::Unauthorized
        );

        // The web server in front, while the service is down.
        for status in [502, 503, 504] {
            assert!(
                matches!(
                    error_for(status, "<html>Bad gateway</html>").await,
                    ClientError::Unreachable(_)
                ),
                "{status}"
            );
        }

        // A redirect is never followed, and anything else is for the log.
        let redirect = error_for(302, "").await;
        assert!(
            matches!(&redirect, ClientError::Failed(text) if text.contains("redirect")),
            "{redirect:?}"
        );
        assert_eq!(
            error_for(500, "oops").await,
            ClientError::Failed("the service answered 500".to_owned())
        );
        assert_eq!(
            error_for(404, "not json").await,
            ClientError::Failed("the service answered 404".to_owned())
        );
    }

    #[tokio::test]
    async fn should_tell_no_answer_from_a_broken_one() {
        let fake = Arc::new(FakeTransport::new());
        fake.on(Method::Get, "/api/v1/me", |_| {
            Err(TransportError::Unreachable("connection refused".to_owned()))
        });
        let client = client(&fake);
        assert_eq!(
            client
                .call::<port::WhoAmI>(&(), &Empty {})
                .await
                .unwrap_err(),
            ClientError::Unreachable("connection refused".to_owned())
        );
        fake.on(Method::Get, "/api/v1/me", |_| {
            Err(TransportError::Other("the answer is too large".to_owned()))
        });
        assert_eq!(
            client
                .call::<port::WhoAmI>(&(), &Empty {})
                .await
                .unwrap_err(),
            ClientError::Failed("the answer is too large".to_owned())
        );
        // A success that is not what the contract says.
        fake.on(Method::Get, "/api/v1/me", |_| {
            Ok(HttpResponse::new(200, r#"{"login": 7}"#))
        });
        let error = client
            .call::<port::WhoAmI>(&(), &Empty {})
            .await
            .unwrap_err();
        assert!(
            matches!(&error, ClientError::Failed(text) if text.contains("could not be read")),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn should_refuse_to_call_the_stream_as_a_plain_call() {
        let fake = Arc::new(FakeTransport::new());
        let error = client(&fake)
            .call::<port::ChangeStream>(&(), &decisions_core::api::StreamQuery::default())
            .await
            .unwrap_err();
        assert!(matches!(error, ClientError::Failed(_)));
        assert!(fake.sent().is_empty());
    }

    #[test]
    fn should_never_print_the_token() {
        let fake = Arc::new(FakeTransport::new());
        let client = client(&fake);
        let shown = format!("{client:?} {client:#?}");
        assert!(!shown.contains(TOKEN), "{shown}");
        assert!(!shown.contains("test-token"), "{shown}");
        assert!(shown.contains("https://decisions.example.org"));
        // Nor do the errors, which carry what the transport said.
        let error = ClientError::Unreachable("connection refused".to_owned());
        assert!(!error.to_string().contains(TOKEN));
    }

    #[test]
    fn should_refuse_a_token_that_could_not_be_sent() {
        let fake: Arc<FakeTransport> = Arc::new(FakeTransport::new());
        for bad in ["", "two words", "line\nbreak", "caf\u{e9}"] {
            let made = ServiceClient::with_transport(
                ServiceAddress::parse("https://decisions.example.org").unwrap(),
                DeviceToken::new(bad.to_owned()),
                fake.clone(),
            );
            assert!(matches!(made, Err(ClientError::Failed(_))), "{bad:?}");
        }
    }

    #[tokio::test]
    async fn should_escape_what_a_person_typed_in_a_search() {
        let fake = Arc::new(FakeTransport::new());
        fake.on(Method::Get, "/api/v1/decisions/find", |_| {
            Ok(HttpResponse::new(200, r#"{"decisions":[]}"#))
        });
        client(&fake)
            .call::<port::FindDecisions>(
                &(),
                &FindDecisionsQuery {
                    text: "a=b&c #d".to_owned(),
                    include_closed: Some(false),
                    ..FindDecisionsQuery::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            fake.sent()[0].query(),
            "text=a%3Db%26c+%23d&includeClosed=false"
        );
    }
}
