# Decisions sweep

Agents are told to file every consequential choice that is the person's with
`decide`, and to ask smaller ones directly. Some will still end a turn with
"which do you prefer?" on a consequential one. The sweep is a scheduled T3 Code
task that catches those. Every few hours it reads the last message of each
thread that ended a turn since its previous run, and puts each choice it finds
at or above the bar in the Inbox as a draft. You confirm a draft into a decision
or dismiss it. A smaller choice asked directly is left alone.

It never decides, never answers, never messages a thread and never changes
code. It only reads threads and runs `decide status`, `decide list`,
`decide find` and `decide draft`. A draft filed twice is kept once, so a run
that repeats work does no harm.

`prompt.md` is the whole task.

## What it needs

- `decide` on the `PATH` of the project the task runs in, set up with
  `decide setup` (see the repository README). Without a team service it still
  works: its drafts are local, on this computer. A draft is in its owner's inbox
  alone, whatever its type.
- T3 Code's thread tools in the run (`t3_thread_list`, `t3_thread_read`) and a
  shell.

## Schedule and model

- **Every 4 hours.** A run with nothing new to read costs little. If you would
  rather it ran only in working hours, use fixed times on weekdays instead.
- **The smallest model that follows the prompt.** The work is reading short
  messages and filling in a filing from what they say, with a hard budget of 60
  threads and 10 drafts a run. Start with the smallest model your T3 Code
  provider offers; move up one size only if drafts come out wrong.

## Create it

In T3 Code, create a scheduled task with:

- **Title:** `Decisions sweep`. The prompt skips threads whose title starts
  with this, so it never reads its own earlier runs.
- **Prompt:** the text of `prompt.md`, pasted in. The task keeps the text, not
  the file: when `prompt.md` changes, update the task.
- **Project:** any project where `decide` is on the `PATH`. The prompt reads
  threads of all projects.
- **Schedule:** an interval of 4 hours (14,400,000 ms).
- **Runs:** one thread shared by all runs, with a fresh session each run, so the
  sweep does not add a thread every four hours.
- **Model:** as above, where T3 Code's task settings offer it.

T3 Code's `schedule_task` tool takes the prompt, the schedule, the project, the
title, the on/off switch and the thread settings. It has no model field, so if
the model cannot be chosen in the task's settings, the run uses the project's
default. Run it once by hand (`run_scheduled_task_now` with its id) and read
its three-line report before you leave it on.

## Pause or remove it

- Pause: call `schedule_task` with the task's id and `enabled: false`, or
  switch it off where T3 Code lists its scheduled tasks. `list_scheduled_tasks`
  gives the id. `enabled: true` starts it again.
- Remove: `delete_scheduled_task` with the id.
- Start over: delete the state file
  `~/Library/Application Support/org.dash.prstatus/decisions/sweeper-state.json`.
  The next run then looks back 24 hours.

## Is it working?

Each run ends with three lines: threads looked at, drafts filed, and anything it
could not read. Over a week, look at PR Status's Inbox:

- **False finds:** drafts you dismissed, against drafts you confirmed. If more
  than about one in three is dismissed, find what the dismissed ones have in
  common and add it to the "Not signs" list in `prompt.md`. The sweep cannot read
  why a draft was dismissed, so this step is yours.
- **Misses:** a choice you met in a thread that has no draft and no decision.
  Note the thread and the words; if it was a pattern, add it to the signs list.
- **The trend:** drafts per week should fall as agents file decisions
  themselves. If they do not, the standing rule in `../rules/decisions.md` is
  not reaching the agents: check that it is in `~/.claude/CLAUDE.md` and
  `~/.codex/AGENTS.md`.

Decisions you mark "not a decision" are read by every run (step 2 of the
prompt), so the sweep stops drafting that kind of question by itself.
