# grokx

用 xAI Grok 订阅(OAuth)驱动本地 agent 的代理 CLI。一次登录,本地代理同时暴露 OpenAI 与 Anthropic 兼容端点。

## 安装

```bash
cargo install --path .
```

## 使用

```bash
grokx login          # 浏览器 PKCE 登录
grokx status         # 查看登录态与有效期
grokx serve --port 8787
```

### Codex CLI(OpenAI 透传)

```bash
codex --model grok-4.3 --base-url http://127.0.0.1:8787/v1 --api-key dummy
```

### Claude Code(Anthropic 翻译)

```bash
ANTHROPIC_BASE_URL=http://127.0.0.1:8787 \
ANTHROPIC_AUTH_TOKEN=dummy \
claude
```

## 搜索(给 agent 当工具)

用 Grok 的联网搜索能力查资料并汇总:

```bash
grokx search "<查询>" [--depth fast|expert|heavy] [--no-x] [--no-web] [--timeout <秒>]
```

- 默认 `--depth expert`、同时搜 web 与 X;输出 Markdown 摘要 + 来源链接。
- `--timeout <秒>` 设置请求超时(默认:fast 60 / expert 180 / heavy 300 秒)。
- **Claude Code**:把 `skills/grok-search/` 复制到 `~/.claude/skills/`(或项目 `.claude/skills/`),Claude 需要联网信息时会自动调用。
- **Codex**:见 [docs/codex-grok-search.md](docs/codex-grok-search.md),把片段加进 `AGENTS.md`。

## 致谢

翻译层 vendor 自 [anthropic-proxy-rs](https://github.com/m0n0x41d/anthropic-proxy-rs)(MIT),见 `NOTICE`。
