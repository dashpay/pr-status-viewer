# Decisions: the agent side

What makes AI coding agents (Claude Code and Codex threads in T3 Code) put a
choice that is the person's in the decisions register with `decide`, instead of
leaving it as a question at the end of a reply.

| Path | What it is |
| --- | --- |
| `rules/decisions.md` | The standing rule, about fifteen lines, for `~/.claude/CLAUDE.md` and `~/.codex/AGENTS.md`. Every agent reads it in every thread. |
| `skills/decide/SKILL.md` | The skill an agent loads when it reaches such a choice: what counts, looking first, a complete filing, who can read it, what to do after filing and when the answer comes, closing one the person asked to have closed, moving one to the team that the person asked to have moved, reading expectations, questions and the roadmap, and setting and moving expectations in the person's name. |
| `sweeper/` | A scheduled T3 Code task that reads the last message of recent threads and drafts the choices agents still left in prose. Its README says how to set it up. |
| `backfill/prompt.md` | A one-time prompt that files the open decisions already written in notes, triage lists and epics. |
| `install.sh` | Installs the skill for Claude Code (and Codex) and prints the rule to paste. |

## How the pieces fit

1. **The rule** makes agents file. It is always loaded, so it is short and works
   on its own: it says what is and is not a decision, which ones are
   consequential enough for the register, to look first, to give every option
   with pros and cons and a pick, that unsure means restricted (DCG team
   members, not the whole team), and to link the
   decision and end the turn.
2. **The skill** says how, in full, when an agent needs it. Where the skill is
   not installed, `decide guide` gives the short version.
3. **`decide`** files, finds and describes decisions. It cannot answer one, so
   no agent can, whatever the text says. It can close one (`decide withdraw`,
   `decide not-a-decision`, `decide replace`), which an agent does only when
   its person asked for it. The register holds it to that person's own open
   decisions, at the version it read and with a reason, and marks each one as
   closed by an agent. It can move one from this computer to the team's
   register (`decide move`), which an agent does only when its person asked for
   that decision to be moved, for everyone on the team or as a restricted one.
   It has to be that person's own and open, at the version the agent read. One
   for the whole team whose wording suggests something that is not public is
   refused without the person's own words that name it. Both decisions
   say that an agent moved it. It also reads the team's
   expectations, questions and roadmap (`decide epic find --item
   owner/name#123` says which epic a pull request belongs to). It changes
   none of them except through `decide expectation set` and `decide
   expectation move`. Both act in the person's name and the register
   marks each step made through an agent. Agents can set ten per person
   in a day. They can make a move only on their person's instruction,
   at the version they read. Moves do not count towards the ten.
4. **The sweep** catches what agents still leave in prose, as drafts in PR
   Status's Inbox for the person to confirm or dismiss.
5. **The backfill** runs once, to move the open decisions already written in
   notes, triage lists and epics into the register.

## The bar

The register is for consequential choices, not every choice that is the
person's. An agent rates a choice by its consequence (high, medium or low; the
skill's section 1 has the tests), then holds it to the bar for the repository:

| Where | Filed |
| --- | --- |
| A core repository: `dashpay/platform`, `tenderdash`, `rs-tenderdash-abci`, `rust-dashcore`, `grovedb`, `dips` and the mobile wallets | High, and medium when it is worth a record |
| Every other repository | High only |

Everything else that is the person's is asked directly in the thread, with the
options and the agent's pick, and the answer is written in the pull request.

This is not the level the register shows. That one is worked out from what a
decision holds up, so a choice that holds up nothing shows as low even when it
is consequential.

The bar is written out in four places, because each has to work on its own:
`rules/decisions.md`, `skills/decide/SKILL.md`, `decide guide`
(`crates/decide/src/guide.rs`) and `sweeper/prompt.md`. Change them together,
then run `agent/install.sh`, paste the rule again, reinstall `decide`, and
update the sweep's scheduled task with the new prompt.

## Install

1. Install and set up the tool, as the repository README's section "The
   `decide` tool" says: `cargo install --path crates/decide`, then
   `decide setup`. Check it with `decide status`.
2. Install the skill: `agent/install.sh --dry-run` to see what it will do, then
   `agent/install.sh`. It copies the skill to `~/.claude/skills/decide/`, and to
   `~/.codex/skills/decide/` when `~/.codex/skills` exists. A different copy
   already there is moved to `skill-backups/` beside the skills folder first.
   Running it again changes nothing; run it after pulling to update.
3. Paste the rule it prints into `~/.claude/CLAUDE.md` and `~/.codex/AGENTS.md`.
   The script never edits those files; it says whether the rule is already in
   each.
4. Set up the sweep: `sweeper/README.md`.
5. Run the backfill once: start a few threads, each with `backfill/prompt.md`
   and one group of notes or issues by feature under its **Items**. Read each
   thread's table before you start the next group.

`agent/install.sh --uninstall` removes the skill it installed. A copy that was
edited since is moved to `skill-backups/` instead of being deleted. The rule
stays where you pasted it until you remove it.

## Is it working?

- **Installed:** a new Claude Code session lists `decide` among its skills, and
  `decide status` shows your login and, with a team service, "the service
  answers".
- **Agents file:** in a new thread, ask for something that is plainly your call,
  for example "Should this project move from SQLite to Postgres? Look at the
  code and tell me." The agent should run `decide find`, file a restricted
  decision with every option, and end its turn with `Decision S-<n>: ...`.
  `decide list --mine` shows it. Answer it in PR Status, with "This computer
  carries out decisions" on, and check that the thread wakes, reads it and
  comments on it.
- **Agents close only what you ask:** file another test decision, and ask the
  thread to withdraw it. PR Status shows it as "Closed by an agent", with the
  reason. A decision you did not name stays open.
- **Agents move only what you name:** file a test decision that stays on this
  computer (`L-<n>`), and ask the thread to move it to the team. It should read a preview first, then end with
  `Decision D-<n>, moved from L-<n>: ...`. Ask for another whose text says "this
  finding is not public": it should come back to you before it moves it to the team.
- **Agents do not over-file:** few decisions marked "not a decision", and few
  that you would rather have been asked in the thread. Many of the first means
  the remit line in the rule is not landing; many of the second means the bar
  is not.
- **Few misses:** the sweep's drafts per week fall over time, and most drafts it
  does file are confirmed, not dismissed (`sweeper/README.md` says how to read
  this).
- **Nothing stuck:** `decide status` shows nothing waiting in the outbox.
