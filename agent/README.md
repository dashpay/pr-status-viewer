# Decisions: the agent side

What makes AI coding agents (Claude Code and Codex threads in T3 Code) put a
choice that is the person's in the decisions register with `decide`, instead of
leaving it as a question at the end of a reply.

| Path | What it is |
| --- | --- |
| `rules/decisions.md` | The standing rule, about a dozen lines, for `~/.claude/CLAUDE.md` and `~/.codex/AGENTS.md`. Every agent reads it in every thread. |
| `skills/decide/SKILL.md` | The skill an agent loads when it reaches such a choice: what counts, looking first, a complete filing, team or restricted, what to do after filing and when the answer comes, and reading expectations, questions and the roadmap. |
| `sweeper/` | A scheduled T3 Code task that reads the last message of recent threads and drafts the choices agents still left in prose. Its README says how to set it up. |
| `backfill/prompt.md` | A one-time prompt that files the open decisions already written in notes, triage lists and epics. |
| `install.sh` | Installs the skill for Claude Code (and Codex) and prints the rule to paste. |

## How the pieces fit

1. **The rule** makes agents file. It is always loaded, so it is short and works
   on its own: it says what is and is not a decision, to look first, to give
   every option with pros and cons and a pick, that unsure means restricted, and
   to link the decision and end the turn.
2. **The skill** says how, in full, when an agent needs it. Where the skill is
   not installed, `decide guide` gives the short version.
3. **`decide`** files, finds and describes decisions. It cannot answer one, so
   no agent can, whatever the text says. It also reads the team's
   expectations, questions and roadmap (`decide epic find --item
   owner/name#123` says which epic a pull request belongs to), and changes
   none of them.
4. **The sweep** catches what agents still leave in prose, as drafts in PR
   Status's Inbox for the person to confirm or dismiss.
5. **The backfill** runs once, to move the open decisions already written in
   notes, triage lists and epics into the register.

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
  decision with every option, and end its turn with `Decision L-<n>: ...`.
  `decide list --mine` shows it. Answer it in PR Status, with "This computer
  carries out decisions" on, and check that the thread wakes, reads it and
  comments on it. Then withdraw the test decision.
- **Agents do not over-file:** few decisions marked "not a decision". Many
  means the remit line in the rule is not landing.
- **Few misses:** the sweep's drafts per week fall over time, and most drafts it
  does file are confirmed, not dismissed (`sweeper/README.md` says how to read
  this).
- **Nothing stuck:** `decide status` shows nothing waiting in the outbox.
