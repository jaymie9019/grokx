---
name: grok-search
description: Use when you need current or up-to-date information from the web or X (Twitter) beyond your knowledge cutoff — recent events, latest releases, real-time facts, library changelogs, breaking news. Runs Grok live search via the grokx CLI and returns a concise summary with source links.
---

# Grok Search

When you need fresh information from the web or X, call the `grokx` CLI:

```bash
grokx search "<a specific, self-contained query>" [--depth fast|expert|heavy] [--no-x] [--no-web] [--timeout <secs>]
```

`--timeout <secs>` sets the request timeout (default by depth: fast 60 / expert 180 / heavy 300). Note: `--depth heavy` can take minutes — if you invoke this, allow a longer command timeout.

## When to use which depth
- `--depth fast` — quick lookups (single agent, low effort).
- `--depth expert` (default) — deeper research, single agent. Good default.
- `--depth heavy` — hard or broad questions; multiple Grok agents collaborate. Slower and more expensive — use sparingly.

## Sources
Both web and X are searched by default. Use `--no-x` to skip X/Twitter, `--no-web` to skip the web.

## Output
The command prints a Markdown summary followed by a `## 来源` section listing source URLs. Read the summary and cite the relevant sources in your answer to the user.

## Prerequisite
The user must have authenticated once with `grokx login`. If the command errors with "not logged in", tell the user to run `grokx login`.
