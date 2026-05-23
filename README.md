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

## 致谢

翻译层 vendor 自 [anthropic-proxy-rs](https://github.com/m0n0x41d/anthropic-proxy-rs)(MIT),见 `NOTICE`。
