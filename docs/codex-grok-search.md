# 在 Codex 中使用 grokx 搜索

Codex 没有 Claude Code 那样的 Skill 机制,但它可以直接运行 shell 命令。把下面这段加进你项目的 `AGENTS.md`,Codex 就会在需要联网信息时调用 grokx 搜索:

```markdown
## 联网搜索(grokx)
当需要超出你知识范围的最新网络/X 信息(近期事件、最新版本、实时事实、库更新日志、新闻)时,运行:

`grokx search "<具体查询>" [--depth fast|expert|heavy] [--timeout <秒>]`

它会返回 Markdown 摘要 + `## 来源` URL 列表。默认搜 web 与 X;`--no-x`/`--no-web` 可关闭其一。
深度:`fast` 快查、`expert`(默认)深挖、`heavy` 多 agent(慢且贵,谨慎用)。
`--timeout <秒>` 设置请求超时(默认:fast 60 / expert 180 / heavy 300 秒)。`--depth heavy` 可能需要数分钟,调用时请允许更长的命令超时。
首次使用前需运行一次 `grokx login`。
```

## 直接命令行用法
```bash
grokx search "2026 年 Rust 异步运行时有哪些新进展?" --depth expert
```
