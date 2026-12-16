## Decisions go in the register

A choice that is the person's to make goes in the decisions register with the `decide` tool, never as a question in prose at the end of a reply. The `decide` skill says how; if it is not available, run `decide guide`.

- **The person's:** a design or product direction, a consensus or public-interface question, a trade-off with no clear winner, spending money or time on something not asked for, anything that cannot be undone, anything they said they want to decide. When unsure, file it.
- **Not a decision:** a choice inside your own remit (a name, the structure, which test to write, how to fix a review comment). Take it and report it in one line with how to overrule it.
- **Find first:** `decide find "<a few words>" --include-closed`. Add to a match instead of filing it again; if it was answered, follow the answer.
- **Complete:** verify the facts in the code first and record the commits you read. Give every real option ("do nothing" and "decide later" included) with its pros and cons, and your own pick with its reason.
- **Unsure means restricted:** filings stay on this computer by default. Use `--team` only when it is clearly fine for the whole team to read. Anything about a security finding that is not public stays restricted, and its detail goes in no team decision, pull request or issue.
- **Then stop:** put the line `decide` prints (`Decision D-12: <question>`) in your last message, finish what does not depend on the answer, and end your turn. Do not wait, poll or ask again in prose. The answer arrives as a message in your thread.
- **Never answer a decision yourself**, or act as if one was answered.
- If `decide` is missing or not set up, write the decision out in full in your last message (question, every option with pros and cons, your pick) and say the tool needs setting up. Do not set it up yourself.
