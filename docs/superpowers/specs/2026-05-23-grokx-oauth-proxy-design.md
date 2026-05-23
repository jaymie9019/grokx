# grokx 设计文档:Grok OAuth 本地代理 CLI

- 日期:2026-05-23
- 状态:已评审,待实现
- 语言/技术栈:Rust

## 1. 概述

`grokx` 是一个用 Rust 编写的单一二进制 CLI 工具。它做两件事:

1. `grokx login`:用 OAuth 2.0 PKCE 在 `auth.x.ai` 完成一次性登录,把 xAI(Grok)的订阅凭证(access/refresh token)存到本地。
2. `grokx serve`:在 `127.0.0.1` 启动一个本地代理,自动注入并刷新 OAuth token,同时对外暴露两套兼容端点:
   - **OpenAI 兼容**(`/v1/chat/completions` 等)——给 Codex CLI、Aider、Continue 等原生说 OpenAI 格式的工具直接透传。
   - **Anthropic 兼容**(`/v1/messages` 等)——给 Claude Code 用,代理把 Anthropic Messages 格式双向翻译成 xAI 的 OpenAI 格式。

目标用户把工具的 base_url 指向本地 grokx 即可零改动使用 Grok 订阅额度,无需手动配置 API Key。

## 2. 目标与非目标

### 目标(MVP)
- 一次性 PKCE 浏览器登录,token 安全存本地并自动刷新。
- 本地代理同时支持 OpenAI 透传与 Anthropic 翻译两条路径(含流式 SSE 与 tool calling)。
- 让 Codex CLI 和 Claude Code 仅改 base_url 即可使用。
- 单一静态二进制,`cargo install` 或拷贝即用。

### 非目标(本期不做)
- API Key 兜底(用户明确暂不需要;若 OAuth 因订阅 tier 返回 403,给出清晰提示即可)。
- 无头/远程(SSH、WSL、device-code)登录(仅做本地桌面浏览器登录;保留手动粘贴回调作为应急)。
- Token 加密存储(用户选择明文存本地,靠文件权限保护)。
- Skill 扩展(x_search / web_search / local_context 等)——列入第二阶段。

## 3. 背景与已核实事实

- **xAI OAuth 走 loopback PKCE。** 已核实的真实参数(来自维护中的参考实现 `ysnock404/opencode-grok-auth`):
  - 认证服务器(issuer):`https://auth.x.ai`(注意:不是早期资料里的 `accounts.x.ai`)
  - 授权端点:`https://auth.x.ai/oauth2/authorize`
  - OIDC discovery:`https://auth.x.ai/.well-known/openid-configuration`(用于取 token 端点)
  - 公开桌面 client_id(非机密):`b1a00492-073a-47ea-816f-4c329264a828`
  - scope:`openid profile email offline_access grok-cli:access api:access`
  - 回调:`http://127.0.0.1:56121/callback`
  - 授权请求额外参数:`state`、`nonce`、`plan=generic`、`referrer=hermes-agent`
  - PKCE:`code_challenge_method=S256`,verifier = 48 字节随机的 base64url
  - 刷新提前量:120s;回调等待超时:180s
  - 上游 API:`https://api.x.ai/v1`
- **xAI 的 Anthropic SDK 兼容已废弃。** 因此 Claude Code(只说 Anthropic Messages API)不能直接指向 xAI,必须由代理做 Anthropic ↔ OpenAI 双向翻译。
- **翻译层有现成可复用代码。** `m0n0x41d/anthropic-proxy-rs`(MIT,v1.1.0 / 2026-04,维护中)实现了 Anthropic→OpenAI 的请求/响应/流式翻译,含 tool calling;其技术栈(axum 0.7 + reqwest 0.12 + tokio + serde + clap + anyhow/thiserror/tracing)与本项目一致,可直接 vendor 复用。

## 4. 架构与数据流

```
Codex CLI ──OpenAI 格式──▶ grokx /v1/chat/completions ──注入token+透传──▶ api.x.ai/v1/chat/completions
Claude Code ──Anthropic 格式──▶ grokx /v1/messages ──翻译+注入token──▶ api.x.ai/v1/chat/completions ──翻译回 Anthropic──▶ Claude Code
```

- 代理只绑 `127.0.0.1`。入站请求携带的 dummy key 默认忽略;可选 `--require-key <token>` 增加同机门禁,防止本机其他进程蹭用代理。
- 所有上游请求由 `TokenManager` 提供有效 access token,集中在 `upstream` 模块注入 `Authorization: Bearer`。

## 5. 模块结构

采用 ② "内联复用"方案:把 `anthropic-proxy-rs` 的 MIT 翻译与类型代码 vendor 进来,外面套自己的 OAuth + axum 代理,并把它原本的"静态 key 上游调用"替换为"注入刷新 token 的上游调用"。

```
grokx/
├── Cargo.toml
├── NOTICE                       # 保留 anthropic-proxy-rs 的 MIT 署名
├── docs/superpowers/specs/      # 本设计文档
├── src/
│   ├── main.rs                  # clap 入口: login / logout / status / serve / models
│   ├── config.rs                # 路径、端口、上游 base_url、OAuth 常量、模型映射默认值
│   ├── auth/
│   │   ├── mod.rs
│   │   ├── oauth.rs             # PKCE、授权 URL、code 换 token、refresh
│   │   ├── callback.rs          # 一次性 loopback server 抓 ?code + 手动粘贴兜底
│   │   └── store.rs             # 读写 ~/.grokx/auth.json(0600)、过期判断
│   ├── tokens.rs                # TokenManager:取有效 token、带 skew 刷新、tokio::Mutex 防并发刷新
│   ├── proxy/
│   │   ├── mod.rs               # axum Router + AppState(reqwest client + TokenManager + cfg)
│   │   ├── openai.rs            # /v1/chat/completions /v1/models /v1/responses 透传
│   │   ├── anthropic.rs         # /v1/messages /v1/messages/count_tokens,调用 vendored translate
│   │   └── upstream.rs          # reqwest 封装,注入 OAuth bearer、401/403/429/网络错误处理
│   └── vendored/                # 来自 anthropic-proxy-rs(MIT),尽量贴近上游、少改动
│       ├── mod.rs
│       ├── models/
│       │   ├── anthropic.rs     # Anthropic Messages API 的 serde 结构
│       │   └── openai.rs        # OpenAI Chat API 的 serde 结构
│       └── translate/
│           ├── core.rs          # 请求/响应翻译(非流式)
│           ├── pipeline.rs      # 翻译流水线编排
│           └── stream.rs        # 上游 OpenAI SSE → Anthropic SSE 事件
└── tests/
    ├── oauth.rs                 # PKCE / 授权 URL / 回调解析 纯函数测试
    ├── translate_smoke.rs       # 围绕我们使用方式的 vendored translate 冒烟测试
    └── proxy_integration.rs     # mock 上游下的端到端测试
```

**关键接缝:** vendored 的 translate 基本是纯函数。`proxy/anthropic.rs` 的职责是:`解析 Anthropic 请求 → 模型映射 → translate 成 OpenAI 请求 → 经 upstream 注入 token 发送 → 流式则用 vendored stream 转换器转回 Anthropic SSE,非流式则 translate 回 Anthropic JSON`。

## 6. 认证与 token 管理

### 6.1 常量(`config.rs`)
见第 3 节"已核实事实"。全部以常量形式集中在 `config.rs`,授权额外参数 `plan=generic`、`referrer=hermes-agent` 一并固定。

### 6.2 `grokx login` 流程(`auth/oauth.rs` + `auth/callback.rs`)
1. 请求 OIDC discovery 取 `token_endpoint`,校验其 host 属于 `.x.ai` 且为 https。
2. 生成 `code_verifier`(48 字节随机 base64url)、`code_challenge = base64url(sha256(verifier))`、`state`、`nonce`。
3. 在 `127.0.0.1:56121` 起一次性 loopback 监听,用 `open` crate 打开浏览器到授权 URL。
4. 接收 `GET /callback?code&state`,校验 `state` 一致,向浏览器返回"可关闭此页"。
5. 用 form 向 token 端点换取 token:`grant_type=authorization_code`、`code`、`redirect_uri`、`client_id`、`code_verifier`、`code_challenge`、`code_challenge_method=S256`。
6. 计算 `expires_at = now + expires_in`,保存 `TokenSet`。

**兜底(`--no-browser` 或端口占用/浏览器打不开):** 打印授权 URL,提示用户在浏览器完成后把回调 URL 或 code 粘回 CLI;解析其中的 `code`/`state`(或纯 code),校验 state 后继续换 token。回调等待超时 180s。

### 6.3 存储(`auth/store.rs`)
- 路径 `~/.grokx/auth.json`,目录权限 0700、文件权限 0600(`std::os::unix::fs::PermissionsExt`)。
- 明文 JSON,结构:`{ access_token, refresh_token, expires_at(unix 秒), id_token?, token_type }`。

### 6.4 `TokenManager`(`tokens.rs`)
- 持有 `Arc<Mutex<TokenSet>>`、reqwest client、token 端点。
- `async fn valid_access_token()`:若 `now >= expires_at - 120s` 则持锁刷新(拿到锁后二次检查,避免并发刷新风暴),否则直接返回当前 token。
- 刷新:`grant_type=refresh_token` + `client_id` + `refresh_token`;成功则落盘新 token。
- 刷新返回 `invalid_grant` / 401 时,返回明确的 `NeedLogin` 错误,提示重新 `grokx login`。

## 7. 代理与翻译

### 7.1 OpenAI 路径(`proxy/openai.rs`)
- `POST /v1/chat/completions`:读取 body,注入 `Authorization: Bearer <valid token>`,转发到 `https://api.x.ai/v1/chat/completions`。
  - `stream:true` 时,直接把上游字节流透传给客户端(`Body::from_stream(resp.bytes_stream())`),不做反序列化。
  - 否则返回上游 JSON。
- `GET /v1/models`、`POST /v1/responses`:纯透传(同样注入 token)。
- 入站鉴权:默认忽略客户端 key;若设置 `--require-key`,校验入站 header 等于该值,否则 401。

### 7.2 Anthropic 路径(`proxy/anthropic.rs`,使用 vendored translate)
- `POST /v1/messages`:
  1. 用 `vendored::models::anthropic` 解析请求。
  2. 模型映射:Claude 模型名 → Grok 模型(默认 `grok-4.3`;Claude Code 用于后台小任务的小模型/haiku 走可配置映射)。映射表可由 `--model-map` 或配置覆盖。
  3. 用 vendored translate 转成 OpenAI Chat 请求。
  4. 经 `upstream` 注入 token 发送到上游。
  5. 流式:用 vendored stream 转换器把上游 OpenAI SSE 转成 Anthropic SSE 事件序列(`message_start` / `content_block_*` / `message_delta` / `message_stop`,含 tool_use 的 `input_json_delta`),经 axum `Sse` 输出。
  6. 非流式:用 vendored translate 把 OpenAI 响应转回 Anthropic JSON(content blocks、`stop_reason` 映射、usage 字段映射)。
- `POST /v1/messages/count_tokens`:做近似估算并返回 `{ input_tokens }`(Claude Code 用它管理上下文;xAI 不一定暴露精确计数端点,故标注为近似)。

### 7.3 上游封装(`proxy/upstream.rs`)
集中构造已授权的 reqwest 请求,统一调用 `TokenManager::valid_access_token()`,并集中处理上游状态码(见第 8 节)。

## 8. 错误处理

- **未登录 / 无 token:** CLI 提示运行 `grokx login`;代理返回 401 并在 body 给出清晰说明。
- **刷新失败(`invalid_grant`/401):** 标记需重新登录,代理返回 401。
- **上游 403(订阅 tier 限制):** 返回提示信息,说明可能是订阅 tier 不支持 OAuth(本期不做 API Key 兜底)。
- **上游 429:** 透传 `Retry-After`。
- **网络/上游不可达:** 返回 502 并附说明。
- **流式中途出错:** 发送终止性 error 事件(Anthropic error SSE / OpenAI error chunk)后关闭流。

## 9. 安全

- 代理仅绑 `127.0.0.1`。
- 全程不打印 token;日志(`tracing`)中 `Authorization` 头脱敏。
- token 文件 0600、目录 0700。
- 可选 `--require-key` 提供同机门禁。

## 10. 测试策略

遵循 TDD,在划算处优先写测试:
- **单元测试**
  - `auth/oauth.rs` 纯函数:PKCE 生成、授权 URL 构造(参数断言)、回调解析(code/state/error 分支)。
  - `tokens.rs`:过期与 skew 逻辑、刷新路径(mock HTTP,如 `wiremock`/`httpmock`)。
  - `auth/store.rs`:读写往返 + 文件权限 0600 校验。
- **集成测试(`proxy_integration.rs`)**:用 mock 上游验证
  - `/v1/chat/completions` 透传(流式 + 非流式)与 token 注入;
  - 未登录时返回 401;
  - `/v1/messages` 端到端(非流式 + 流式各一条)经 vendored translate 正确产出。
- **vendored translate**:保留其上游自带测试作为冒烟保障,不重写。
- **手动验证**:真实登录后,分别把 Codex CLI 与 Claude Code 指向本地代理跑通。

## 11. 依赖(crate 选型)

| 用途 | crate |
|------|-------|
| 异步运行时 | `tokio` |
| HTTP 服务 | `axum` 0.7(http2) |
| HTTP 客户端 | `reqwest` 0.12(json, stream, rustls-tls) |
| 序列化 | `serde` + `serde_json` |
| 异步流 | `futures` / `tokio-stream` / `async-stream` |
| CLI | `clap` 4(derive) |
| PKCE | `sha2` + `base64` + `rand` + `url`(手写,透明) |
| 打开浏览器 | `open` |
| 错误 | `anyhow` + `thiserror` |
| 日志 | `tracing` + `tracing-subscriber` |
| 家目录 | `dirs` |
| 测试 mock | `wiremock`(或 `httpmock`) |

`profile.release` 采用 size 优化(`opt-level="z"`, `lto`, `codegen-units=1`, `strip`, `panic="abort"`),与 vendored 上游一致,产出小体积二进制。

## 12. 许可证

vendored 自 `anthropic-proxy-rs` 的代码为 MIT。需在仓库根 `NOTICE`(或 `THIRD_PARTY_LICENSES`)保留原始版权与许可证声明,并在 vendored 文件保留必要的来源注释。grokx 自身许可证待定(建议 MIT,以保持兼容)。

## 13. 使用配置示例

```bash
# 登录(本地桌面浏览器 PKCE)
grokx login

# 启动代理
grokx serve --port 8787

# Codex CLI(OpenAI 透传)
codex --model grok-4.3 --base-url http://127.0.0.1:8787/v1 --api-key dummy

# Claude Code(Anthropic 翻译路径)
ANTHROPIC_BASE_URL=http://127.0.0.1:8787 \
ANTHROPIC_AUTH_TOKEN=dummy \
claude
```

## 14. 分阶段

- **MVP(本设计):** OAuth 登录 + token 管理 + 双格式代理(OpenAI 透传 + Anthropic 翻译)+ CLI(login/logout/status/serve/models)。
- **第二阶段:** Skill 扩展(`grokx skill add x-search` 等),把 Grok 原生工具(x_search / web_search / local_context)通过代理的 tool 注入暴露给上层 agent。

## 15. 风险与待确认

- **订阅 tier 限制:** 部分订阅 tier 的 OAuth 可能被 xAI 限制返回 403。本期仅给出清晰提示,不做 API Key 兜底;若实际遇到,再评估加兜底。
- **OAuth 参数随 xAI 变动:** client_id / 授权额外参数(`referrer=hermes-agent` 等)是公开桌面客户端约定,xAI 若调整需跟进;discovery 用于动态获取 token 端点可缓解一部分。
- **`count_tokens` 为近似:** 若上游无精确计数端点,Claude Code 的上下文管理基于估算,可能略有偏差。
- **vendored 代码维护:** 需关注 `anthropic-proxy-rs` 上游更新,必要时同步翻译逻辑修复。
