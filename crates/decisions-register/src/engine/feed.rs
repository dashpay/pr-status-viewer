//! The feed: the team's open and recently closed decisions, questions and
//! expectations, for other tools.
//!
//! Every rule is core's: which records are in it, what each says and in
//! what order ([`decisions_core::feed`]). The engine loads the records and
//! the epics on one consistent view of the file, asks core, and pages the
//! answer. The feed lives only in the team's register: a restricted store
//! on one computer refuses the call, so nothing of one ever reaches it.

use chrono::{DateTime, Utc};
use decisions_core::api::{ApiError, ErrorCode, ReadFeedQuery, RoadmapWorld};
use decisions_core::feed::{self, FEED_VERSION, FeedFilter, FeedKind, FeedPage, FeedPlace};
use decisions_core::ids::StoreKind;
use decisions_core::limits::page_size;
use decisions_core::port::{self, Endpoint};

use super::{Caller, Register};
use crate::rows;
use crate::text::Cursor;

fn kind_number(kind: FeedKind) -> u8 {
    match kind {
        FeedKind::Decision => 0,
        FeedKind::Question => 1,
        FeedKind::Expectation => 2,
    }
}

fn kind_of(number: u8) -> Option<FeedKind> {
    match number {
        0 => Some(FeedKind::Decision),
        1 => Some(FeedKind::Question),
        2 => Some(FeedKind::Expectation),
        _ => None,
    }
}

impl Register {
    fn feed_is_the_teams(&self) -> Result<(), ApiError> {
        match self.kind {
            StoreKind::Service => Ok(()),
            StoreKind::Local => Err(ApiError::new(
                ErrorCode::NotAllowed,
                "The feed is the team's register's, not one computer's.",
            )),
        }
    }

    /// Reads one page of the feed. Everyone signed in can read it, and a
    /// feed token can read nothing else. Who is calling changes nothing in
    /// the answer: the feed has no "mine".
    pub fn read_feed(
        &self,
        caller: &Caller,
        query: ReadFeedQuery,
        now: DateTime<Utc>,
    ) -> Result<FeedPage, ApiError> {
        caller.gate(port::ReadFeed::NAME)?;
        self.feed_is_the_teams()?;
        let filter = FeedFilter::of(&query)?;
        let after = match query.cursor.as_deref().map(Cursor::decode).transpose()? {
            None => None,
            Some(Cursor::Feed { kind, number }) => Some(FeedPlace {
                kind: kind_of(kind).ok_or_else(Cursor::refused)?,
                number,
            }),
            Some(_) => return Err(Cursor::refused().into()),
        };
        let limit = page_size(query.limit) as usize;
        self.read(now, |ctx| {
            let questions = rows::load_questions(ctx.conn)?;
            let expectations = rows::load_expectations(ctx.conn)?;
            let epics = rows::load_epics(ctx.conn)?;
            let world = RoadmapWorld::new(&ctx.world, &questions, &expectations);
            let all = feed::items(&world, &epics, &filter, now);
            let (items, next) = feed::page(all, after, limit);
            Ok(FeedPage {
                version: FEED_VERSION,
                generated_at: now,
                items,
                next_cursor: next.map(|place| {
                    Cursor::Feed {
                        kind: kind_number(place.kind),
                        number: place.number,
                    }
                    .encode()
                }),
            })
        })
    }
}
