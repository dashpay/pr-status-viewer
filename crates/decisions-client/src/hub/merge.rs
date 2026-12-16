//! One list out of two: the team's rows and this computer's rows, merged
//! in the order each store keeps its own, a page at a time.
//!
//! Each store pages with a cursor that means nothing outside it. The
//! merged list's cursor holds, for each store, the store's own cursor of
//! the page being read, how many rows of that page have already been
//! returned, and the size the page was read with. It is written as
//! `m1.` followed by that as JSON in URL-safe base64, and means nothing
//! to whoever carries it: it is passed back unchanged to get the next
//! page, and may not be kept for long.

use std::cmp::Ordering;
use std::collections::VecDeque;
use std::future::Future;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use decisions_core::api::{ApiError, Page};
use decisions_core::limits::page_size;
use decisions_core::validate::Problem;
use serde::{Deserialize, Serialize};

use super::{HubError, Merged};

/// What every merged cursor starts with.
const PREFIX: &str = "m1.";

/// Where reading has got to in one store.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct Place {
    /// The store's own cursor of the page being read. `None` for its
    /// first page.
    #[serde(rename = "c")]
    cursor: Option<String>,
    /// How many rows of that page have already been returned.
    #[serde(rename = "k")]
    taken: u32,
    /// The size that page was read with, so the same rows come back.
    #[serde(rename = "n")]
    size: u32,
    /// True when the store has no more rows.
    #[serde(rename = "d")]
    done: bool,
}

/// Where reading has got to in both stores.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub(crate) struct MergedCursor {
    #[serde(rename = "t")]
    team: Place,
    #[serde(rename = "l")]
    local: Place,
}

impl MergedCursor {
    pub(crate) fn encode(&self) -> String {
        // Two small structs of text and numbers: writing them as JSON
        // cannot fail.
        let json = serde_json::to_vec(self).unwrap_or_default();
        format!("{PREFIX}{}", URL_SAFE_NO_PAD.encode(json))
    }

    /// Reads a cursor that was handed back, refusing anything this crate
    /// did not hand out.
    pub(crate) fn decode(text: &str) -> Result<Self, HubError> {
        text.strip_prefix(PREFIX)
            .and_then(|encoded| URL_SAFE_NO_PAD.decode(encoded).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .ok_or_else(|| {
                HubError::Api(ApiError::invalid(vec![Problem::new(
                    "cursor",
                    "The cursor is not one this list handed out. Start again from the first page.",
                )]))
            })
    }
}

/// One store being read.
struct Reader<T> {
    place: Place,
    /// False for a store that takes no part: there is none, or it cannot
    /// be reached.
    active: bool,
    /// Rows read and not yet returned.
    buffer: VecDeque<T>,
    /// The store's cursor after the rows in `buffer`.
    next: Option<String>,
}

impl<T> Reader<T> {
    fn new(place: Place, active: bool) -> Self {
        Self {
            place,
            active,
            buffer: VecDeque::new(),
            next: None,
        }
    }

    fn head(&self) -> Option<&T> {
        self.buffer.front().filter(|_| self.active)
    }

    /// Moves on from a page that has been used up.
    fn advance(&mut self) {
        match self.next.take() {
            Some(next) => {
                self.place.cursor = Some(next);
                self.place.taken = 0;
                self.place.size = 0;
            }
            None => self.place.done = true,
        }
    }

    fn pop(&mut self) -> Option<T> {
        let item = self.buffer.pop_front()?;
        self.place.taken = self.place.taken.saturating_add(1);
        if self.buffer.is_empty() {
            self.advance();
        }
        Some(item)
    }

    /// Reads from the store until there is a row to look at, or the store
    /// has none left.
    async fn fill<F, Fut>(&mut self, fetch: &F, size: u32) -> Result<(), HubError>
    where
        F: Fn(Option<String>, u32) -> Fut,
        Fut: Future<Output = Result<Page<T>, HubError>>,
    {
        while self.active && self.buffer.is_empty() && !self.place.done {
            // A page that was begun is read again with the size it was
            // begun with, so "the first k rows" are the same rows.
            let read_with = if self.place.taken > 0 && self.place.size > 0 {
                self.place.size
            } else {
                size
            };
            let page = fetch(self.place.cursor.clone(), read_with).await?;
            self.place.size = read_with;
            self.next = page.next_cursor;
            self.buffer = page
                .items
                .into_iter()
                .skip(self.place.taken as usize)
                .collect();
            if self.buffer.is_empty() {
                self.advance();
            }
        }
        Ok(())
    }
}

/// Reads one page of the merged list.
///
/// `team` and `local` each read one page of their store from a cursor of
/// that store. `first` says which of two rows comes first; it must agree
/// with the order both stores use, and must not call two different rows
/// equal. When the service cannot be reached and this computer's register
/// takes part, the page holds this computer's rows and says so.
pub(crate) async fn merge_pages<T, TF, TFut, LF, LFut>(
    limit: Option<u32>,
    cursor: Option<&str>,
    with_local: bool,
    team: TF,
    local: LF,
    first: impl Fn(&T, &T) -> Ordering,
) -> Result<Merged<Page<T>>, HubError>
where
    TF: Fn(Option<String>, u32) -> TFut,
    TFut: Future<Output = Result<Page<T>, HubError>>,
    LF: Fn(Option<String>, u32) -> LFut,
    LFut: Future<Output = Result<Page<T>, HubError>>,
{
    let size = page_size(limit);
    let start = cursor
        .map(MergedCursor::decode)
        .transpose()?
        .unwrap_or_default();
    let mut team_rows = Reader::new(start.team, true);
    let mut local_rows = Reader::new(start.local, with_local);
    let mut items = Vec::with_capacity(size as usize);
    let mut team_missing = None;
    while items.len() < size as usize {
        match team_rows.fill(&team, size).await {
            Ok(()) => {}
            Err(HubError::Unavailable(unavailable)) if with_local => {
                team_missing = Some(unavailable);
                team_rows.active = false;
            }
            Err(error) => return Err(error),
        }
        local_rows.fill(&local, size).await?;
        let take_team = match (team_rows.head(), local_rows.head()) {
            (Some(a), Some(b)) => first(a, b) != Ordering::Greater,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => break,
        };
        let taken = if take_team {
            team_rows.pop()
        } else {
            local_rows.pop()
        };
        items.extend(taken);
    }
    let more = [&team_rows, &local_rows]
        .iter()
        .any(|reader| reader.active && !reader.place.done);
    let next_cursor = more.then(|| {
        MergedCursor {
            team: team_rows.place,
            local: local_rows.place,
        }
        .encode()
    });
    Ok(Merged {
        value: Page { items, next_cursor },
        team_missing,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use decisions_core::api::ErrorCode;
    use pretty_assertions::assert_eq;

    use super::*;
    use crate::hub::{ConnectionState, Unavailable};

    /// A store of numbers in order, paged with cursors only it can read.
    struct Store {
        rows: Vec<u32>,
        reads: RefCell<Vec<(Option<String>, u32)>>,
        fail: Option<HubError>,
    }

    impl Store {
        fn of(rows: &[u32]) -> Self {
            Self {
                rows: rows.to_vec(),
                reads: RefCell::new(Vec::new()),
                fail: None,
            }
        }

        async fn page(&self, cursor: Option<String>, limit: u32) -> Result<Page<u32>, HubError> {
            self.reads.borrow_mut().push((cursor.clone(), limit));
            if let Some(error) = &self.fail {
                return Err(error.clone());
            }
            let start = match cursor {
                None => 0,
                Some(cursor) => cursor
                    .strip_prefix("store:")
                    .and_then(|at| at.parse::<usize>().ok())
                    .expect("a store is only given its own cursors"),
            };
            let end = (start + limit as usize).min(self.rows.len());
            Ok(Page {
                items: self.rows[start..end].to_vec(),
                next_cursor: (end < self.rows.len()).then(|| format!("store:{end}")),
            })
        }
    }

    async fn read(
        team: &Store,
        local: &Store,
        limit: u32,
        cursor: Option<&str>,
        with_local: bool,
    ) -> Result<Merged<Page<u32>>, HubError> {
        merge_pages(
            Some(limit),
            cursor,
            with_local,
            |cursor, limit| team.page(cursor, limit),
            |cursor, limit| local.page(cursor, limit),
            |a: &u32, b: &u32| a.cmp(b),
        )
        .await
    }

    /// Every page of the merged list, read with the cursor each page
    /// gives.
    async fn all(team: &Store, local: &Store, limit: u32) -> Vec<Vec<u32>> {
        let mut pages = Vec::new();
        let mut cursor: Option<String> = None;
        loop {
            let page = read(team, local, limit, cursor.as_deref(), true)
                .await
                .unwrap()
                .value;
            pages.push(page.items);
            match page.next_cursor {
                Some(next) => cursor = Some(next),
                None => return pages,
            }
            assert!(pages.len() < 100, "the list never ended");
        }
    }

    #[tokio::test]
    async fn should_merge_two_stores_in_order_across_pages() {
        let team = Store::of(&[1, 4, 5, 8, 9, 12, 13]);
        let local = Store::of(&[2, 3, 6, 7, 10, 11]);
        let expected: Vec<u32> = (1..=13).collect();
        for limit in 1..=14 {
            let pages = all(&team, &local, limit).await;
            let merged: Vec<u32> = pages.iter().flatten().copied().collect();
            assert_eq!(merged, expected, "with pages of {limit}");
            // Every page but the last is full, and the last is not empty.
            for page in &pages[..pages.len() - 1] {
                assert_eq!(page.len(), limit as usize, "with pages of {limit}");
            }
            assert!(!pages[pages.len() - 1].is_empty(), "with pages of {limit}");
        }
    }

    #[tokio::test]
    async fn should_read_each_store_only_with_its_own_cursors() {
        let team = Store::of(&[1, 2, 3, 4, 5, 6]);
        let local = Store::of(&[10, 20]);
        let pages = all(&team, &local, 4).await;
        assert_eq!(pages, vec![vec![1, 2, 3, 4], vec![5, 6, 10, 20]]);
        // The team's second page was asked for with the team's cursor.
        assert!(
            team.reads
                .borrow()
                .contains(&(Some("store:4".to_owned()), 4))
        );
        // The local page, begun on the first call and not used, was read
        // again from its start.
        assert!(
            local
                .reads
                .borrow()
                .iter()
                .all(|(cursor, _)| cursor.is_none())
        );
    }

    #[tokio::test]
    async fn should_end_at_once_when_both_stores_are_empty_or_one_is() {
        let none = Store::of(&[]);
        let page = read(&none, &none, 10, None, true).await.unwrap().value;
        assert!(page.items.is_empty());
        assert_eq!(page.next_cursor, None);

        let some = Store::of(&[1, 2, 3]);
        assert_eq!(all(&some, &none, 2).await, vec![vec![1, 2], vec![3]]);
        assert_eq!(all(&none, &some, 2).await, vec![vec![1, 2], vec![3]]);
        // A store that holds exactly one page ends without an empty page.
        assert_eq!(all(&some, &none, 3).await, vec![vec![1, 2, 3]]);
    }

    #[tokio::test]
    async fn should_leave_this_computers_register_out_when_there_is_none() {
        let team = Store::of(&[1, 2, 3]);
        let local = Store::of(&[100]);
        let page = read(&team, &local, 10, None, false).await.unwrap();
        assert_eq!(page.value.items, vec![1, 2, 3]);
        assert_eq!(page.value.next_cursor, None);
        assert_eq!(page.team_missing, None);
        assert!(local.reads.borrow().is_empty());
    }

    fn unreachable() -> HubError {
        HubError::Unavailable(Unavailable {
            state: ConnectionState::Unreachable,
            message: "The decisions service could not be reached.".to_owned(),
        })
    }

    #[tokio::test]
    async fn should_answer_with_this_computers_rows_when_the_service_cannot_be_reached() {
        let mut team = Store::of(&[1, 2, 3]);
        team.fail = Some(unreachable());
        let local = Store::of(&[10, 20, 30]);
        let page = read(&team, &local, 2, None, true).await.unwrap();
        assert_eq!(page.value.items, vec![10, 20]);
        assert_eq!(
            page.team_missing.as_ref().map(|missing| missing.state),
            Some(ConnectionState::Unreachable)
        );
        // The list goes on while this computer has rows, and ends with
        // them: it does not hand out pages for a service that is away.
        let next = page.value.next_cursor.unwrap();
        let page = read(&team, &local, 2, Some(&next), true).await.unwrap();
        assert_eq!(page.value.items, vec![30]);
        assert_eq!(page.value.next_cursor, None);

        // With no register on this device there is nothing to show.
        let error = read(&team, &local, 2, None, false).await.unwrap_err();
        assert_eq!(error, unreachable());
        // A refusal by the service is never hidden.
        team.fail = Some(HubError::Api(ApiError::new(
            ErrorCode::InvalidInput,
            "The search text is too long.",
        )));
        let error = read(&team, &local, 2, None, true).await.unwrap_err();
        assert!(matches!(error, HubError::Api(_)));
    }

    #[tokio::test]
    async fn should_refuse_a_cursor_it_did_not_hand_out() {
        let store = Store::of(&[1]);
        for bad in ["", "abc", "m1.", "m1.not-base64!", "store:4"] {
            let error = read(&store, &store, 2, Some(bad), true).await.unwrap_err();
            let HubError::Api(error) = error else {
                panic!("{bad}");
            };
            assert_eq!(error.code, ErrorCode::InvalidInput, "{bad}");
            assert_eq!(error.problems[0].field, "cursor");
        }
        let cursor = MergedCursor::default().encode();
        assert!(cursor.starts_with("m1."));
        assert_eq!(
            MergedCursor::decode(&cursor).unwrap(),
            MergedCursor::default()
        );
    }

    #[tokio::test]
    async fn should_keep_its_place_when_the_page_size_changes_between_pages() {
        let team = Store::of(&[1, 3, 5, 7, 9]);
        let local = Store::of(&[2, 4, 6, 8, 10]);
        let first = read(&team, &local, 3, None, true).await.unwrap().value;
        assert_eq!(first.items, vec![1, 2, 3]);
        let second = read(&team, &local, 5, first.next_cursor.as_deref(), true)
            .await
            .unwrap()
            .value;
        assert_eq!(second.items, vec![4, 5, 6, 7, 8]);
        let third = read(&team, &local, 50, second.next_cursor.as_deref(), true)
            .await
            .unwrap()
            .value;
        assert_eq!(third.items, vec![9, 10]);
        assert_eq!(third.next_cursor, None);
    }
}
