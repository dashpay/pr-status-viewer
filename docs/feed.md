# The decisions feed

A read-only feed of the team's decisions register for other tools: the
open decisions, questions and expectations, the ones closed in the last
two weeks, whose move each one is, its date, and what waits on it.

It is written for two readers:

- **The roadmap tool** ([dashpay/roadmap](https://github.com/dashpay/roadmap)),
  so its daily post can say "blocked by D-35, waiting on petra" instead of
  a vague "resolve the limits and fees decisions".
- **PR Hygiene**, which may want the decisions that hold up a given pull
  request.

Everything below is what the service in this repository does today. The
format is pinned by a test (`crates/decisions-core/tests/fixtures/feed.json`)
and described by a JSON Schema (`schemas/feed.schema.json`).

## What is in it, and what never is

- Decisions (`D-12`), questions (`Q-3`) and expectations (`E-7`) of the
  team's register.
- Every open one, and every one that closed in the last 14 days (or as
  many days as you ask, up to 90).
- Never a decision kept "only on this Mac": those live on one person's
  computer, never reach the service, and have no feed.
- Not the decision's options, its grading, the decider's note on the
  answer, the history or comments. A link to agent threads and to work not
  started yet is left out too. Each item has a `url` to its page for the
  rest, for people who can sign in.

## How a tool signs in

With a **feed token**. It reads the feed and nothing else: not who it is,
not a decision, not the change stream. Every other call is refused with
`403 not_allowed` (a request the service cannot read at all may get its
`404` or `422` first; neither holds anything of the register).

Only an admin of the register makes one, and the token is that admin's:
taking the admin off the list revokes it. On the computer that runs the
service:

```sh
decisions-service device create --login <admin-login> --name "Roadmap tool" --feed
```

The token is printed once, alone, on standard output, and is not stored
(only its SHA-256 is). Revoke it with `decisions-service device revoke
<id>` (the id is in `decisions-service device list`, kind `feed`), or from
the admin's device list.

Send it as `Authorization: Bearer <token>`. Keep it where only the tool
can read it; never in a repository, a log or a URL.

A person's own token and an agent's token can read the feed too, so you
can try it with your own. A tool that runs by itself should hold a feed
token, never a person's: a person's token can also answer decisions.

## Who may hold a token, and where what it reads may go

The register's owner has set this rule. The service cannot see where a
tool posts, so a tool's owner agrees to it when they ask for a token.

- **Only tools the team runs** get a feed token, today the roadmap tool
  and PR Hygiene. An admin makes one when the tool's owner asks.
- **The token may sit where the tool runs for the team**, including its
  owner's own computer while it runs there. Keep it where only the tool
  can read it.
- **What the tool reads stays inside the team.** It may appear in the
  team's private Slack channels and in views only the team can open.
- **Never anywhere public.** Nothing from the feed, not even an id or a
  state, goes into a public project board field, a public dashboard or
  API, an issue or pull request comment, or a public repository. PR
  Hygiene may use the feed for a private view, but not for its public
  dashboard or its unauthenticated API.
- **Never into a model's prompt that runs with shell or file tools.**
  Feed text is written by people and agents: treat it as untrusted.

A tool that cannot keep to this does not get a token. If one stops
keeping to it, an admin revokes its token.

## The call

```
GET {base}/api/v1/feed
Authorization: Bearer <token>
Accept: application/json
If-None-Match: <the ETag you got last time>   (optional)
```

`{base}` is the service's address, such as `https://decisions.example.org`.
The service follows no redirect and sends none: treat a 3xx as a failure.

Every query parameter is optional:

| Parameter | What it does | Default |
| --- | --- | --- |
| `kind` | Only `decision`, `question` or `expectation` | All three |
| `blocks` | Only the items that this issue or pull request waits on, written `owner/name#123`: they name it in `blocks`, or concern a roadmap epic whose GitHub issue it is | All |
| `closedWithinDays` | How many days a closed item stays in the feed after it closed; `0` for open items only; at most `90` | `14` |
| `limit` | Items per page, 1 to 200 | `50` |
| `cursor` | The `nextCursor` of the page before, sent with the same other parameters as that page | The first page |

### Answers

| Status | When | Body |
| --- | --- | --- |
| `200` | A page | A feed page (below), with an `ETag` header |
| `304` | `If-None-Match` held this page's `ETag`: nothing changed | None. The `ETag` header again |
| `401` | No token, or one the service does not know or has revoked | The error body |
| `403` | The token may not do this (only for calls other than the feed) | The error body |
| `422` | A parameter is wrong, or the cursor is not one the feed handed out | The error body; `problems` names the parameter when the service could tell which |
| `503` | The register cannot answer right now | The error body |

The error body is always:

```json
{ "code": "invalid_input", "message": "One plain sentence.", "problems": [{ "field": "blocks", "message": "..." }], "currentVersion": null, "retryAfterSeconds": null }
```

Every answer has `Cache-Control: no-store`. The `ETag` is weak
(`W/"..."`): two pages with the same tag hold the same items and differ
only in `generatedAt`. Keep the tag with your copy and send it back in
`If-None-Match`; a `304` means that page is still as you have it. Each
page has its own tag, so this saves the most when the whole feed fits in
one page (`limit=200`). The service still
reads the register each time, so please do not ask more than about once a
minute.

### Paging

Items come in one fixed order: decisions, then questions, then
expectations, each by number. Ask for the first page, then keep asking
with `cursor=<nextCursor>` and the same other parameters until
`nextCursor` is `null`. A cursor is a place in that order, not a copy of
your query: with other parameters it would skip or repeat items. It means
nothing to you and may stop working: on a `422` whose problem is at
`cursor`, start again from the first page. Each page is read live, so an
item that changed between two pages shows as it was when its page was
read; the next full read has it as it is.

## A page

```json
{
  "version": 1,
  "generatedAt": "2026-12-20T12:00:00Z",
  "items": [ /* feed items, below */ ],
  "nextCursor": null
}
```

- `version`: the format's version, `1`. Refuse a version you do not know.
- `generatedAt`: when the register was read, in UTC. The feed is live:
  there is no snapshot that could be stale, so there is no age to check.
- `items`: this page's items.
- `nextCursor`: see Paging.

## An item

One decision waiting for its decider, as the fixture has it:

```json
{
  "id": "D-35",
  "kind": "decision",
  "url": "https://decisions.example.org/#/d/D-35",
  "title": "How many identity keys may one identity hold?",
  "open": true,
  "status": "needsYou",
  "statusLabel": "Needs you",
  "from": "ana",
  "to": "petra",
  "team": null,
  "waitsOn": "petra",
  "alsoWaitsOn": [],
  "waitingSince": null,
  "dueOn": "2026-12-19",
  "late": true,
  "answerOverdue": false,
  "level": "critical",
  "standing": null,
  "project": "dashpay/platform",
  "blocks": [
    { "kind": "epicIssue", "repo": "dashpay/platform", "number": 7020, "key": "dashpay/platform#7020", "url": "https://github.com/dashpay/platform/issues/7020" },
    { "kind": "pullRequest", "repo": "dashpay/platform", "number": 7044, "key": "dashpay/platform#7044", "url": "https://github.com/dashpay/platform/pull/7044" }
  ],
  "blockedBy": [
    { "kind": "pullRequest", "repo": "dashpay/platform", "number": 7001, "key": "dashpay/platform#7001", "url": "https://github.com/dashpay/platform/pull/7001" }
  ],
  "epics": [
    {
      "id": "R-3",
      "title": "Limits and fees decisions",
      "open": true,
      "issue": { "repo": "dashpay/platform", "number": 7020, "key": "dashpay/platform#7020", "url": "https://github.com/dashpay/platform/issues/7020" },
      "url": "https://decisions.example.org/#/r/R-3"
    }
  ],
  "answer": null,
  "createdAt": "2026-12-16T12:00:00Z",
  "updatedAt": "2026-12-17T12:00:00Z",
  "closedAt": null
}
```

The whole example page, with an answered decision, an open and an
answered question and a late expectation, is
[`crates/decisions-core/tests/fixtures/feed.json`](../crates/decisions-core/tests/fixtures/feed.json).

| Field | Meaning |
| --- | --- |
| `id` | `D-<n>`, `Q-<n>` or `E-<n>`. Never changes |
| `kind` | `decision`, `question` or `expectation` |
| `url` | Its page on the register's web page. `null` when the service has no public address set |
| `title` | The decision's question, the question, or what is expected. Written by a person or an agent: plain text, never markup. Escape it before you put it in Slack |
| `open` | True while someone still has to act on it |
| `status` | Where it stands, in its kind's own words (table below) |
| `statusLabel` | `status` in words for people |
| `from` | Who raised it: filed the decision, asked the question, expects the expectation. A GitHub login |
| `to` | Who it is for: the decider, whoever is asked, whoever it is expected of. For a team, the person who answers for it |
| `team` | The team it was raised with, when it was a team; `to` answers for it |
| `waitsOn` | Whose move it is, when it waits on someone's answer (below). Else `null` |
| `alsoWaitsOn` | Who else it waits on, for a decision several people take together. Else empty |
| `waitingSince` | Since when it has waited on `waitsOn`; questions and expectations only |
| `dueOn` | Its date, `YYYY-MM-DD`: for a decision the UTC date of its due time, for an expectation the date asked for or agreed. Questions have none |
| `late` | Past its date and not done: a decision from its due time, an expectation from the day after its date |
| `answerOverdue` | Has waited on `waitsOn` for more than two days (questions and expectations) |
| `level` | An open decision's importance as the register's rules give it at `generatedAt` (or as a person set it): `critical`, `high`, `medium`, `low`. Else `null` |
| `standing` | An expectation's standing today, sub-expectations included: `unanswered`, `onTrack`, `atRisk`, `late`, `met`, `metLate`, `notMet`, `declined`, `withdrawn` |
| `project` | The repository it is about, `owner/name` in lower case |
| `blocks` | What waits on it (targets, below) |
| `blockedBy` | What it waits on: a decision's "blocked by" links, an expectation's decisions |
| `epics` | The register's roadmap epics it concerns: joined to the epic, or naming the epic's GitHub issue. While it is open it is in each one's way |
| `answer` | For an answered decision or question: `option` (`B`, or the question's choice such as `Yes`; `null` for an answer in the answerer's own words), `text` (plain text; an answer in the answerer's own words can run to several lines, so flatten it before a one-line post), `by`, `at` (a changed answer has the time of the change) |
| `createdAt`, `updatedAt` | When it was raised, when its record last changed |
| `closedAt` | When it stopped being open; `null` while it is open. It stays put when a closed item changes later (a question's answer changed, a reason given for a missed date); for a decision closed without an answer (withdrawn, replaced, not a decision) it is the time of its last change. `closedWithinDays` counts from it |

### `status` by kind

| Kind | Open | Closed |
| --- | --- | --- |
| decision | `draft`, `grading`, `needsYou`, `deferred` | answered: `decided`, `carriedOut`, `done`; not answered: `withdrawn`, `replaced`, `notADecision` |
| question | `asked`, `clarifying` (it asked back, and waits on the asker) | `answered`, `withdrawn` |
| expectation | `proposed`, `asked` (a follow-up waits for a reply), `countered` (another date was offered), `agreed`, `delivered` (reported done, not yet confirmed) | `met`, `notMet`, `declined`, `withdrawn` |

### Whose move it is

- A decision several people take together waits on whoever has to act: the
  ones who have not chosen, the ones asked to agree to an override, or all
  who decide it. `waitsOn` is the first of them and `alsoWaitsOn` the rest.
- Any other decision in `needsYou` waits on its decider, from the moment it is
  filed; a grading someone asked for runs while it waits there. `draft`
  and `grading` are only ever seen on older records, briefly: the register
  hands them to their deciders. One in `deferred` waits on its date or
  event. For "who will decide", use `to`.
- A question waits on whoever is asked, or on the asker after it was
  asked back.
- An expectation waits on whoever it is of while it is `proposed`, and on
  whoever expects it after a follow-up, a counter-offer or a report that
  it is done. An `agreed` expectation waits on nobody's answer, only on
  the work, which is `to`'s.

### Targets

`blocks` and `blockedBy` hold objects tagged by `kind`:

| `kind` | Fields |
| --- | --- |
| `pullRequest` | `repo`, `number`, `key`, `url` |
| `issue` | `repo`, `number`, `key`, `url` |
| `epicIssue` | `repo`, `number`, `key`, `url`: the GitHub issue of a roadmap epic, such as one labelled `roadmap-epic` |
| `decision` | `id` (`D-<n>`), `url` |

`repo` is `owner/name` and `key` is `owner/name#number`, both in lower
case, so they compare as strings with what the roadmap tool and PR
Hygiene already key pull requests by.

## Joining it with what you have

The keys are the ones the roadmap tool already holds:

| You have | Match it with |
| --- | --- |
| An epic's issue number in `primary_repo` (`epics[].issue_number` in `roadmap-state.json`) | `"<primary_repo>#<issue_number>"`, lower case, against `epics[].issue.key` of each item, and against `blocks[].key` where `blocks[].kind` is `epicIssue` (a record can name the epic issue even when the register has no epic for it) |
| The epic marker `<!-- dash-roadmap-epic: platform/<release>/<slug> -->` | Not in the feed: the register never reads issue bodies. Go from the marker to the issue number first, as the tool already does |
| A pull request key, `owner/repo#number` | `blocks[].key` where `blocks[].kind` is `pullRequest`; or ask the service with `?blocks=owner/repo#number` |
| A GitHub login (an epic owner, a PR author) | `waitsOn`, `to`, `from`. Compare without regard to case |

For the roadmap's post, for each epic, the open items in its way:

```python
def in_the_way(items, epic_key):
    for item in items:
        if not item["open"]:
            continue
        epics = {e["issue"]["key"] for e in item["epics"] if e["issue"]}
        named = {t["key"] for t in item["blocks"] if t["kind"] == "epicIssue"}
        if epic_key in epics or epic_key in named:
            yield item

# "Blocked by D-35 (waiting on petra, due 2026-12-19, late)"
def phrase(item):
    who = item["waitsOn"] or item["to"]
    parts = [f"waiting on {who}"]
    if item["dueOn"]:
        parts.append(f"due {item['dueOn']}")
    if item["late"]:
        parts.append("late")
    return f"blocked by {item['id']} ({', '.join(parts)})"
```

A recently answered decision is there too, for a "since yesterday" line:
`open` is false, `closedAt` is recent, and `answer.text` is the answer.

For PR Hygiene, the open items a pull request waits on (decisions, and
questions or expectations that name it) are one call. It may show them in a
private view only (see who may hold a token):

```
GET {base}/api/v1/feed?blocks=dashpay/platform%237044&closedWithinDays=0
```

(`#` is `%23` in a query string.)

## A reader, in the roadmap tool's style

```python
import json
from urllib.parse import urlencode
from urllib.request import HTTPRedirectHandler, Request, build_opener
from urllib.error import HTTPError


class RejectRedirects(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def read_feed(base, token, etag=None, **query):
    """Every item of the feed, and a tag to send next time.

    Returns (None, etag) when nothing changed since `etag`. The tag is
    kept only when the whole feed fit on one page: the tag of a first
    page says nothing about the pages after it.
    """
    opener = build_opener(RejectRedirects())
    items, cursor, pages, tag = [], None, 0, None
    query.setdefault("limit", 200)
    while True:
        params = dict(query, **({"cursor": cursor} if cursor else {}))
        url = f"{base.rstrip('/')}/api/v1/feed?{urlencode(params)}"
        headers = {"Accept": "application/json", "Authorization": f"Bearer {token}"}
        if etag and cursor is None:
            headers["If-None-Match"] = etag
        try:
            with opener.open(Request(url, headers=headers), timeout=15) as response:
                page = json.load(response)
                tag = response.headers.get("ETag")
        except HTTPError as error:
            if error.code == 304:
                return None, etag
            raise
        if page.get("version") != 1:
            raise ValueError(f"Unknown feed version: {page.get('version')}")
        pages += 1
        items.extend(page["items"])
        cursor = page["nextCursor"]
        if cursor is None:
            return items, tag if pages == 1 else None
```

With `limit=200`, a register of up to 200 open and recent items is one
call, and one `304` when nothing changed. Past that, read every page each
time.

## Stability

- `version` is `1`. A field is never renamed, removed or given another
  meaning without a new version, and a new version would come at a new
  path as well as a new number.
- Fields may be added within version 1: ignore fields you do not know.
  Every field listed here is always present, `null` when it has no value.
- The lists of values (`kind`, `status`, `standing`, `level`, a target's
  `kind`) are closed within version 1, as the schema has them: a new
  value comes with a new version. A tolerant reader that treats a value
  it does not know as "unknown" loses nothing.
- `schemas/feed.schema.json` describes version 1; it is generated from
  the types the service answers with, and a test fails when the two
  differ.

## What it is not

- Not a push. There are no webhooks: poll it.
- Not public. Every call needs a token; without one every answer is the
  same `401`, whatever was asked.
- Not for republishing. What a tool reads stays inside the team (see who
  may hold a token).
- Not a way to change anything. A feed token can make no other call.
