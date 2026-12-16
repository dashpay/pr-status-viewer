//! Server-sent events: the bytes of a stream turned into its messages.
//! Pure, and fed in pieces of any size.

/// The most bytes one message, or one line that has not ended yet, may
/// take. A change message is a few hundred bytes.
pub const MAX_EVENT_BYTES: usize = 256 * 1024;

/// One message of a stream.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SseEvent {
    /// The `event:` name. Empty when the message gave none.
    pub name: String,
    /// The `data:` lines, joined by line breaks.
    pub data: String,
    /// The `id:` of the message, when it gave one.
    pub id: Option<String>,
}

/// A stream sent more than [`MAX_EVENT_BYTES`] without ending a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the stream sent a message larger than {MAX_EVENT_BYTES} bytes")]
pub struct TooLarge;

/// Reads server-sent events from bytes as they arrive. A message may be
/// split anywhere, in the middle of a line or of a character.
#[derive(Debug, Default)]
pub struct SseParser {
    /// Bytes of a line that has not ended yet.
    line: Vec<u8>,
    /// The message being read.
    name: String,
    data: String,
    id: Option<String>,
    /// True once the message being read has a `data:` line.
    has_data: bool,
    /// True when the last byte seen was a carriage return, so a line feed
    /// that follows belongs to the same line end.
    after_cr: bool,
}

impl SseParser {
    /// A parser at the start of a stream.
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes the next bytes and answers with the messages they complete,
    /// in order. Comment lines (the keep-alive) and messages without data
    /// produce nothing.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Vec<SseEvent>, TooLarge> {
        let mut events = Vec::new();
        for &byte in bytes {
            match byte {
                b'\n' if self.after_cr => self.after_cr = false,
                b'\n' | b'\r' => {
                    self.after_cr = byte == b'\r';
                    if let Some(event) = self.end_line() {
                        events.push(event);
                    }
                }
                other => {
                    self.after_cr = false;
                    if self.line.len() >= MAX_EVENT_BYTES {
                        return Err(TooLarge);
                    }
                    self.line.push(other);
                }
            }
        }
        Ok(events)
    }

    /// Handles one whole line. A blank line ends the message.
    fn end_line(&mut self) -> Option<SseEvent> {
        let line = std::mem::take(&mut self.line);
        if line.is_empty() {
            return self.dispatch();
        }
        let line = String::from_utf8_lossy(&line);
        if line.starts_with(':') {
            return None;
        }
        let (field, value) = match line.split_once(':') {
            Some((field, value)) => (field, value.strip_prefix(' ').unwrap_or(value)),
            None => (line.as_ref(), ""),
        };
        match field {
            "event" => self.name = value.to_owned(),
            "data" => {
                if self.has_data {
                    self.data.push('\n');
                }
                // A stream that never ends a message is cut off by the
                // limit on a line; this keeps many short lines bounded too.
                if self.data.len() + value.len() <= MAX_EVENT_BYTES {
                    self.data.push_str(value);
                }
                self.has_data = true;
            }
            "id" if !value.contains('\0') => self.id = Some(value.to_owned()),
            _ => {}
        }
        None
    }

    fn dispatch(&mut self) -> Option<SseEvent> {
        let event = SseEvent {
            name: std::mem::take(&mut self.name),
            data: std::mem::take(&mut self.data),
            id: self.id.take(),
        };
        let had_data = std::mem::take(&mut self.has_data);
        had_data.then_some(event)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    fn change(id: &str, data: &str) -> SseEvent {
        SseEvent {
            name: "change".to_owned(),
            data: data.to_owned(),
            id: Some(id.to_owned()),
        }
    }

    #[test]
    fn should_read_a_message_with_its_name_data_and_id() {
        let mut parser = SseParser::new();
        let events = parser
            .push(b"event: change\nid: 41\ndata: {\"seq\":41}\n\n")
            .unwrap();
        assert_eq!(events, vec![change("41", "{\"seq\":41}")]);
        // Nothing is left over for the next message.
        let events = parser.push(b"event: change\nid: 42\ndata: x\n\n").unwrap();
        assert_eq!(events, vec![change("42", "x")]);
    }

    #[test]
    fn should_read_the_same_messages_however_the_bytes_are_split() {
        let whole = "event: change\nid: 7\ndata: {\"subject\":\"decision\",\"q\":\"caf\u{e9}?\"}\n\n: keep-alive\n\nevent: change\r\nid: 8\r\ndata: second\r\n\r\n";
        let expected = vec![
            change("7", "{\"subject\":\"decision\",\"q\":\"caf\u{e9}?\"}"),
            change("8", "second"),
        ];
        let bytes = whole.as_bytes();
        // Every way of cutting the stream in two, the middle of the
        // two-byte character and of the line ends included.
        for cut in 0..=bytes.len() {
            let mut parser = SseParser::new();
            let mut events = parser.push(&bytes[..cut]).unwrap();
            events.extend(parser.push(&bytes[cut..]).unwrap());
            assert_eq!(events, expected, "cut at {cut}");
        }
        // One byte at a time.
        let mut parser = SseParser::new();
        let mut events = Vec::new();
        for byte in bytes {
            events.extend(parser.push(&[*byte]).unwrap());
        }
        assert_eq!(events, expected);
    }

    #[test]
    fn should_ignore_comments_and_messages_without_data() {
        let mut parser = SseParser::new();
        assert_eq!(parser.push(b": keep-alive\n\n").unwrap(), Vec::new());
        assert_eq!(parser.push(b"event: change\n\n").unwrap(), Vec::new());
        assert_eq!(parser.push(b"retry: 3000\n\n").unwrap(), Vec::new());
        // A name given to a message without data does not leak into the
        // next one.
        let events = parser.push(b"data: plain\n\n").unwrap();
        assert_eq!(
            events,
            vec![SseEvent {
                name: String::new(),
                data: "plain".to_owned(),
                id: None,
            }]
        );
    }

    #[test]
    fn should_join_data_lines_and_take_values_with_or_without_a_space() {
        let mut parser = SseParser::new();
        let events = parser
            .push(b"data:first\ndata: second\ndata\ndata:  two spaces\n\n")
            .unwrap();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].data, "first\nsecond\n\n two spaces");
    }

    #[test]
    fn should_take_bare_carriage_returns_as_line_ends() {
        let mut parser = SseParser::new();
        let events = parser.push(b"event: change\rid: 3\rdata: x\r\r").unwrap();
        assert_eq!(events, vec![change("3", "x")]);
    }

    #[test]
    fn should_stop_at_a_line_that_never_ends() {
        let mut parser = SseParser::new();
        let chunk = vec![b'x'; 64 * 1024];
        let mut refused = false;
        for _ in 0..8 {
            if parser.push(&chunk).is_err() {
                refused = true;
                break;
            }
        }
        assert!(refused);
    }
}
