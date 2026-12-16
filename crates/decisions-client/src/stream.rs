//! The change stream of the service: `GET /api/v1/stream`, read as
//! server-sent events, reconnecting by itself.

use std::time::Duration;

use decisions_core::api::ChangeEvent;
use decisions_core::api::routes::{STREAM, STREAM_EVENT_NAME};
use decisions_core::port::Method;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::client::{ClientError, ServiceClient, refusal};
use crate::sse::SseParser;
use crate::transport::{HttpRequest, MAX_BODY, STREAM_IDLE_TIMEOUT, Streaming};

/// The first wait before connecting again. It doubles with each failure.
pub const FIRST_RETRY: Duration = Duration::from_secs(1);
/// The longest wait before connecting again.
pub const LONGEST_RETRY: Duration = Duration::from_secs(60);

/// How many messages may wait for the reader before the stream pauses.
const BUFFER: usize = 256;

/// What the stream reports.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StreamEvent {
    /// The stream is open: changes will arrive as they happen. Sent after
    /// every connection, the first and each one after a loss. Whoever
    /// reads the stream should read again what it shows, because changes
    /// made before the first one seen are not replayed.
    Connected,
    /// Something changed in the register.
    Change(ChangeEvent),
    /// The stream was lost, and why. It connects again by itself, except
    /// after [`ClientError::Unauthorized`], which ends it: the token is no
    /// longer good.
    Lost(ClientError),
}

/// The change stream, being followed. Dropping it ends the connection and
/// the task that reads it.
#[derive(Debug)]
pub struct ServiceChanges {
    receiver: mpsc::Receiver<StreamEvent>,
    task: JoinHandle<()>,
}

impl ServiceChanges {
    pub(crate) fn start(client: ServiceClient, after: Option<u64>) -> Self {
        let (sender, receiver) = mpsc::channel(BUFFER);
        let task = tokio::spawn(follow(client, after, sender));
        Self { receiver, task }
    }

    /// The next thing the stream has to say. `None` when it has ended: the
    /// service refused the token.
    pub async fn next(&mut self) -> Option<StreamEvent> {
        self.receiver.recv().await
    }
}

impl Drop for ServiceChanges {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The wait before the next attempt: doubles from [`FIRST_RETRY`] up to
/// [`LONGEST_RETRY`].
pub(crate) fn retry_delay(failures: u32) -> Duration {
    let doubled = FIRST_RETRY.saturating_mul(1u32 << failures.min(16));
    doubled.min(LONGEST_RETRY)
}

async fn follow(client: ServiceClient, after: Option<u64>, sender: mpsc::Sender<StreamEvent>) {
    let mut last = after;
    let mut failures: u32 = 0;
    loop {
        let lost = match open(&client, last).await {
            Ok(stream) => {
                if sender.send(StreamEvent::Connected).await.is_err() {
                    return;
                }
                failures = 0;
                match read(stream, &mut last, &sender).await {
                    Ok(lost) => lost,
                    // Nobody is listening any more.
                    Err(Gone) => return,
                }
            }
            Err(error) => Some(error),
        };
        match lost {
            Some(ClientError::Unauthorized) => {
                let _ = sender
                    .send(StreamEvent::Lost(ClientError::Unauthorized))
                    .await;
                return;
            }
            Some(error) => {
                if sender.send(StreamEvent::Lost(error)).await.is_err() {
                    return;
                }
                tokio::time::sleep(retry_delay(failures)).await;
                failures = failures.saturating_add(1);
            }
            // The service ended the stream itself, as it does every hour
            // so that a revoked token stops hearing of changes.
            None => tokio::time::sleep(FIRST_RETRY).await,
        }
    }
}

/// Opens the stream, resuming after `last` when there is one.
async fn open(client: &ServiceClient, last: Option<u64>) -> Result<Streaming, ClientError> {
    let mut request = HttpRequest::new(Method::Get, client.address().join(STREAM));
    request.set_header("accept", "text/event-stream");
    if let Some(seq) = last {
        // What a browser sends when it reconnects; the service reads it
        // as "changes after this one".
        request.set_header("last-event-id", seq.to_string());
    }
    client.authorize(&mut request);
    let mut stream = client.transport().open(request).await?;
    if (200..300).contains(&stream.status) {
        return Ok(stream);
    }
    // A refusal: its body is the service's error, and small.
    let mut body: Vec<u8> = Vec::new();
    while let Ok(Some(Ok(chunk))) =
        tokio::time::timeout(STREAM_IDLE_TIMEOUT, stream.body.next()).await
    {
        if body.len() + chunk.len() > MAX_BODY {
            break;
        }
        body.extend_from_slice(&chunk);
    }
    Err(refusal(stream.status, &String::from_utf8_lossy(&body)))
}

/// The reader of the stream went away.
struct Gone;

/// Reads an open stream until it ends or breaks. Answers with why it was
/// lost, or `None` when the service ended it.
async fn read(
    mut stream: Streaming,
    last: &mut Option<u64>,
    sender: &mpsc::Sender<StreamEvent>,
) -> Result<Option<ClientError>, Gone> {
    let mut parser = SseParser::new();
    loop {
        let chunk = match tokio::time::timeout(STREAM_IDLE_TIMEOUT, stream.body.next()).await {
            Ok(Some(Ok(chunk))) => chunk,
            Ok(Some(Err(error))) => return Ok(Some(error.into())),
            Ok(None) => return Ok(None),
            Err(_) => {
                return Ok(Some(ClientError::Unreachable(
                    "the stream went silent".to_owned(),
                )));
            }
        };
        let events = match parser.push(&chunk) {
            Ok(events) => events,
            Err(error) => return Ok(Some(ClientError::Failed(error.to_string()))),
        };
        for event in events {
            if event.name != STREAM_EVENT_NAME {
                continue;
            }
            // A message this build cannot read is skipped, not fatal: a
            // newer service may send kinds of change it does not know.
            let Ok(change) = serde_json::from_str::<ChangeEvent>(&event.data) else {
                continue;
            };
            if last.is_some_and(|seen| change.seq() <= seen) {
                continue;
            }
            *last = Some(change.seq());
            if sender.send(StreamEvent::Change(change)).await.is_err() {
                return Err(Gone);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use decisions_core::api::{ApiError, ChangeKind, DeviceToken, ErrorCode};
    use decisions_core::ids::DecisionId;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::address::ServiceAddress;
    use crate::fake::{Attempt, FakeTransport, Step};
    use crate::transport::TransportError;

    fn client(fake: &Arc<FakeTransport>) -> ServiceClient {
        ServiceClient::with_transport(
            ServiceAddress::parse("https://decisions.example.org").unwrap(),
            DeviceToken::new("dcs_stream-token".to_owned()),
            fake.clone(),
        )
        .unwrap()
    }

    fn change(seq: u64) -> ChangeEvent {
        ChangeEvent::Decision {
            seq,
            at: "2026-12-16T12:00:00Z".parse().unwrap(),
            decision: DecisionId::service(12),
            version: seq,
            change: ChangeKind::Edited,
        }
    }

    fn message(seq: u64) -> String {
        format!(
            "event: change\nid: {seq}\ndata: {}\n\n",
            serde_json::to_string(&change(seq)).unwrap()
        )
    }

    #[test]
    fn should_wait_longer_after_each_failure_up_to_a_minute() {
        assert_eq!(retry_delay(0), Duration::from_secs(1));
        assert_eq!(retry_delay(1), Duration::from_secs(2));
        assert_eq!(retry_delay(3), Duration::from_secs(8));
        assert_eq!(retry_delay(6), Duration::from_secs(60));
        assert_eq!(retry_delay(40), Duration::from_secs(60));
        assert_eq!(retry_delay(u32::MAX), Duration::from_secs(60));
    }

    #[tokio::test(start_paused = true)]
    async fn should_read_changes_split_across_chunks() {
        let fake = Arc::new(FakeTransport::new());
        let first = message(41);
        let (head, tail) = first.split_at(first.len() / 2);
        fake.stream(Attempt::Answer(
            200,
            vec![
                Step::text(": keep-alive\n\n"),
                Step::text(head),
                Step::Wait(Duration::from_secs(1)),
                Step::text(tail),
                Step::text(&format!("{}{}", message(42), message(43))),
                Step::Hang,
            ],
        ));
        let mut changes = client(&fake).changes(None);
        assert_eq!(changes.next().await, Some(StreamEvent::Connected));
        for seq in 41..=43 {
            assert_eq!(changes.next().await, Some(StreamEvent::Change(change(seq))));
        }
        let opened = fake.opened();
        assert_eq!(opened.len(), 1);
        assert_eq!(opened[0].url, "https://decisions.example.org/api/v1/stream");
        assert_eq!(
            opened[0].header("authorization"),
            Some("Bearer dcs_stream-token")
        );
        assert_eq!(opened[0].header("accept"), Some("text/event-stream"));
        assert_eq!(opened[0].header("last-event-id"), None);
    }

    #[tokio::test(start_paused = true)]
    async fn should_connect_again_after_the_last_change_it_saw() {
        let fake = Arc::new(FakeTransport::new());
        // A stream that breaks after one change, two failed attempts, and
        // a stream that replays what was already seen before going on.
        fake.stream(Attempt::Answer(
            200,
            vec![
                Step::text(&message(7)),
                Step::Fail(TransportError::Other("connection reset".to_owned())),
            ],
        ));
        fake.stream(Attempt::Refused(TransportError::Unreachable(
            "connection refused".to_owned(),
        )));
        fake.stream(Attempt::Answer(502, vec![Step::text("Bad gateway")]));
        fake.stream(Attempt::Answer(
            200,
            vec![Step::text(&message(7)), Step::text(&message(8)), Step::Hang],
        ));
        let started = tokio::time::Instant::now();
        let mut changes = client(&fake).changes(Some(5));
        assert_eq!(changes.next().await, Some(StreamEvent::Connected));
        assert_eq!(changes.next().await, Some(StreamEvent::Change(change(7))));
        assert_eq!(
            changes.next().await,
            Some(StreamEvent::Lost(ClientError::Failed(
                "connection reset".to_owned()
            )))
        );
        assert_eq!(
            changes.next().await,
            Some(StreamEvent::Lost(ClientError::Unreachable(
                "connection refused".to_owned()
            )))
        );
        assert!(matches!(
            changes.next().await,
            Some(StreamEvent::Lost(ClientError::Unreachable(_)))
        ));
        assert_eq!(changes.next().await, Some(StreamEvent::Connected));
        // Change 7 came again and is not reported twice.
        assert_eq!(changes.next().await, Some(StreamEvent::Change(change(8))));
        // It waited 1, 2 and 4 seconds between the attempts.
        assert_eq!(started.elapsed(), Duration::from_secs(7));

        let resumed: Vec<Option<String>> = fake
            .opened()
            .iter()
            .map(|request| request.header("last-event-id").map(str::to_owned))
            .collect();
        assert_eq!(
            resumed,
            vec![
                Some("5".to_owned()),
                Some("7".to_owned()),
                Some("7".to_owned()),
                Some("7".to_owned())
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn should_connect_again_when_the_service_ends_the_stream_or_goes_silent() {
        let fake = Arc::new(FakeTransport::new());
        // The service ends the stream itself: no loss is reported.
        fake.stream(Attempt::Answer(200, vec![Step::text(&message(1))]));
        // Then one that says nothing at all, not even a keep-alive.
        fake.stream(Attempt::Answer(200, vec![Step::Hang]));
        fake.stream(Attempt::Answer(
            200,
            vec![Step::text(&message(2)), Step::Hang],
        ));
        let mut changes = client(&fake).changes(None);
        assert_eq!(changes.next().await, Some(StreamEvent::Connected));
        assert_eq!(changes.next().await, Some(StreamEvent::Change(change(1))));
        assert_eq!(changes.next().await, Some(StreamEvent::Connected));
        assert_eq!(
            changes.next().await,
            Some(StreamEvent::Lost(ClientError::Unreachable(
                "the stream went silent".to_owned()
            )))
        );
        assert_eq!(changes.next().await, Some(StreamEvent::Connected));
        assert_eq!(changes.next().await, Some(StreamEvent::Change(change(2))));
    }

    #[tokio::test(start_paused = true)]
    async fn should_end_when_the_token_is_no_longer_good() {
        let fake = Arc::new(FakeTransport::new());
        let body = serde_json::to_string(&ApiError::new(
            ErrorCode::Unauthorized,
            "Sign in to use the register.",
        ))
        .unwrap();
        fake.stream(Attempt::Answer(401, vec![Step::text(&body)]));
        let mut changes = client(&fake).changes(None);
        assert_eq!(
            changes.next().await,
            Some(StreamEvent::Lost(ClientError::Unauthorized))
        );
        assert_eq!(changes.next().await, None);
        assert_eq!(fake.opened().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn should_skip_what_is_not_a_change_it_can_read() {
        let fake = Arc::new(FakeTransport::new());
        fake.stream(Attempt::Answer(
            200,
            vec![
                Step::text("event: other\ndata: {}\n\n"),
                Step::text("event: change\ndata: not json\n\n"),
                Step::text("event: change\ndata: {\"subject\":\"somethingNew\",\"seq\":3}\n\n"),
                Step::text(&message(4)),
                Step::Hang,
            ],
        ));
        let mut changes = client(&fake).changes(None);
        assert_eq!(changes.next().await, Some(StreamEvent::Connected));
        assert_eq!(changes.next().await, Some(StreamEvent::Change(change(4))));
    }

    #[tokio::test(start_paused = true)]
    async fn should_stop_reading_when_it_is_dropped() {
        let fake = Arc::new(FakeTransport::new());
        for _ in 0..3 {
            fake.stream(Attempt::Refused(TransportError::Unreachable(
                "connection refused".to_owned(),
            )));
        }
        let mut changes = client(&fake).changes(None);
        assert!(matches!(
            changes.next().await,
            Some(StreamEvent::Lost(ClientError::Unreachable(_)))
        ));
        drop(changes);
        // However long it is left, no further attempt is made.
        tokio::time::sleep(Duration::from_secs(600)).await;
        assert_eq!(fake.opened().len(), 1);
    }
}
