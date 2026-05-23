# grokx search 设计文档:Grok 联网搜索 CLI + Skill

- 日期:2026-05-23
- 状态:已评审,待实现
- 关联:在现有 `grokx`(OAuth 代理 CLI)基础上新增搜索能力

## 1. 概述

给 `grokx` 新增 `grokx search <query>` 子命令:一个**独立 CLI**(无需先启动 `grokx serve`),复用现有 OAuth 凭证调用 xAI 的 **Responses API + 服务端搜索工具**(`web_search`/`x_search`),让 Grok 联网/查 X 搜集资料并汇总,输出「Markdown 摘要 + 来源列表」到 stdout。

配套交付:给 Claude Code 一个 **Skill**(`SKILL.md`,自动在需要联网信息时调用该命令),给 Codex 一段 **AGENTS.md 说明**。让两个 agent 把 Grok 的搜索当作一个工具来用——模型仍是 agent 自己的,只把"联网搜资料"这件事外包给 Grok。

## 2. 目标与非目标

### 目标(MVP)
- `grokx search <query> [--depth fast|expert|heavy] [--no-web] [--no-x]`,复用 OAuth(自动刷新),输出 Markdown 摘要 + 来源。
- 三档深度:`fast` / `expert`(默认) / `heavy`(多 agent)。
- 默认同时启用 `web_search` 和 `x_search`。
- Claude Code Skill + Codex AGENTS.md 接入说明。
- 结构化解析来源 URL(方案 A)。

### 非目标(本期不做)
- `--json` 结构化输出(只做 Markdown;后续可加)。
- 日期范围、域名/handle 过滤等高级搜索参数(YAGNI)。
- `code_interpreter`、`collections_search` 工具(不属于"上网搜资料")。
- MCP 服务器接入(本期用 CLI + Skill/说明;MCP 留作后续)。
- 修复 `status`/`models` 命令不自动刷新 token 的旧缺口(与本功能无关,保持现状)。

## 3. 背景:xAI 搜索能力调研(已核实,2026-05)

- **旧的 Live Search(`search_parameters`)已于 2026-01-12 下线**(返回 410),改用 **Responses API + 服务端工具**。
- 端点:`POST https://api.x.ai/v1/responses`,认证 `Authorization: Bearer <token>`(本项目 OAuth token 直接可用,与 chat/completions 同源)。
- 服务端工具目录:
  - `web_search` —— 实时网页搜索 + 浏览网页(参数:`allowed_domains`/`excluded_domains` 各≤5 互斥、`enable_image_understanding`)。新闻类已并入 web_search,无单独 news/rss 工具。
  - `x_search` —— 搜 X 帖子/用户/讨论串(参数:`allowed_x_handles`/`excluded_x_handles` 各≤20 互斥、`from_date`/`to_date`、图/视频理解)。
  - `code_interpreter`、`collections_search` —— 本期不用。
- 工具采集的信息会自动返回**来源 URL**(引用)。计费 = token 用量 + 工具调用次数。
- **深度档对应("Expert/Heavy")**(用账号 `grokx models` 实测确认可用):
  - 可用模型:`grok-4.3`、`grok-4.20-0309-reasoning`、`grok-4.20-0309-non-reasoning`、`grok-4.20-multi-agent-0309`、`grok-build-0.1`、`grok-imagine-*`。
  - `grok-4.3` 支持 `reasoning_effort`(Chat) / `reasoning.effort`(Responses),取值 none/low/medium/high(默认 low)。→ 网页 "Expert/Thinks hard"。
  - `grok-4.20-multi-agent-0309`:`reasoning.effort` 控制**协同的 agent 数量**(不是推理深度)。→ 网页 "Heavy/Team of Experts"。

## 4. 架构与数据流

```
Claude Code (Skill) / Codex (AGENTS.md 指引) ──shell──▶ grokx search "<query>" --depth expert
  grokx:
   TokenManager.from_disk → valid_access_token()        (按需自动刷新)
   → POST api.x.ai/v1/responses
        { model(按 depth), instructions, input:[query], tools:[web_search,(x_search)], reasoning:{effort}, stream:false }
   → parse_response: 提取正文 + 来源 URL
   → render_markdown: 正文 + "## 来源"
   → stdout
  agent 读 stdout,使用并引用来源
```

独立 CLI:不依赖 `grokx serve`。复用 `TokenManager` 使搜索路径享有自动刷新。

## 5. 模块结构(在现有 crate 上新增)

```
src/
├── search.rs                 # 新增:Depth 枚举、Source 开关、build_request(纯)、
│                             #       parse_response(纯)、render_markdown(纯)、
│                             #       search_core(async,可测)、run_search(async 编排)
├── cli.rs                    # 加 Search 子命令 + 分发 run_search
├── lib.rs                    # 加 pub mod search;
├── config.rs                 # 加 MULTI_AGENT_MODEL 常量
skills/
└── grok-search/SKILL.md      # Claude Code 技能
docs/
└── codex-grok-search.md      # 给 Codex 的 AGENTS.md 片段 + 用法
tests/
├── fixtures/responses_search.json   # 真实 /v1/responses 返回样本(实现第一步抓取)
├── search_request.rs         # build_request 单测
├── search_parse.rs           # parse_response + render_markdown(基于 fixture)
└── search_core.rs            # wiremock 集成测试
```

`build_request` / `parse_response` / `render_markdown` 为纯函数;`search_core(client, base_url, token, query, depth, sources) -> Result<String>` 为可测 async 核心(wiremock 可测);`run_search` 只负责拿 token 后调 `search_core` 并打印。与现有代理同款可测结构。

## 6. CLI 命令

```
grokx search <QUERY> [--depth fast|expert|heavy] [--no-web] [--no-x]
```
- `QUERY`:必填字符串(agent 加引号传整句)。
- `--depth`:枚举,默认 `expert`。
- `--no-web` / `--no-x`:默认两源都开,用于各自关闭。两个都关 → 报错(至少留一个源)。
- 本期不加 `--json` 与高级参数。

## 7. depth → 模型 + effort 映射

常量集中在 `config.rs`(`DEFAULT_MODEL = "grok-4.3"` 已有;新增 `MULTI_AGENT_MODEL = "grok-4.20-multi-agent-0309"`)。

| `--depth` | model | `reasoning.effort` | 说明 |
|---|---|---|---|
| `fast` | `grok-4.3` | `low` | 快查 |
| `expert`(默认) | `grok-4.3` | `high` | 深挖,单 agent |
| `heavy` | `grok-4.20-multi-agent-0309` | `high` | 多 agent 协同(effort 控制 agent 数) |

## 8. Responses 请求形状(`build_request` 纯函数产出)

```json
{
  "model": "<按 depth>",
  "instructions": "You are a research assistant. Use web/X search to answer with up-to-date facts. Be concise. Reply in the same language as the user's question. Always cite sources.",
  "input": [{"role": "user", "content": "<QUERY>"}],
  "tools": [{"type": "web_search"}, {"type": "x_search"}],
  "reasoning": {"effort": "<按 depth>"},
  "stream": false
}
```
- `tools` 按启用的源拼接(默认两个;`--no-x` 去掉 `x_search`;`--no-web` 去掉 `web_search`)。
- `instructions` / `reasoning` 字段是否被原样接受,以实现第一步的真实冒烟为准;若 `instructions` 不被支持,改用 `input` 里 system 消息等价兜底。

## 9. 返回解析与输出

**`parse_response`(纯函数,防御式遍历 `serde_json::Value`,抗结构漂移):**
- 正文:拼接 `output[].content[]` 中 `type == "output_text"` 的 `text`。
- 来源:从 `content[].annotations[]` 收集 `type` 含 `citation`/`url` 的项的 `url`(+`title`);再兜底扫顶层可能的 `citations` 字段。按 URL 去重、保序。
- 产出 `SearchResult { answer: String, citations: Vec<Citation { url: String, title: Option<String> }> }`。
- 确切字段路径以 `tests/fixtures/responses_search.json` 为准。

**`render_markdown(&SearchResult) -> String`:**
```
<正文摘要>

## 来源
1. [标题或URL](https://…)
2. …
```
无结构化来源时省略「## 来源」段,并在 stderr 提示一句(便于排查)。

**`search_core` / `run_search`:** 见第 5 节。`run_search`:解析/校验参数 → `TokenManager::from_disk` 取 token(失败→提示 `grokx login`)→ `search_core` → 打印 stdout。

## 10. Claude Code Skill(`skills/grok-search/SKILL.md`)

frontmatter:
```
---
name: grok-search
description: Use when you need current/up-to-date information from the web or X (Twitter) beyond your knowledge cutoff — recent events, latest releases, real-time facts, library changelogs, news. Runs Grok live search and returns a summary with sources.
---
```
正文要点:何时用;调用 `grokx search "<具体查询>" [--depth fast|expert|heavy]`;`--depth` 默认 expert,fast 快查、heavy 多 agent(更慢更贵);`--no-x`/`--no-web` 控源;读取 Markdown 摘要并在回答中引用「## 来源」里的 URL;若报「not logged in」提示用户先 `grokx login`。README 注明安装到 `~/.claude/skills/grok-search/` 或项目 `.claude/skills/`。

## 11. Codex 接入(`docs/codex-grok-search.md`)

一段可粘进项目 `AGENTS.md` 的说明 + 示例,告诉 Codex:需要联网/X 的最新信息时运行 `grokx search "<query>" [--depth …]`,它返回 Markdown 摘要 + 来源;首次需 `grokx login`。README 链接到该文档。

## 12. 错误处理

- 未登录 / token 失效不可刷新 → 清晰提示运行 `grokx login`,退出码非 0。
- 上游 403 → 提示可能是订阅 tier 不支持该模型/工具。
- 其它 4xx/5xx → 带 status + body 文本。
- 无可用源(两源都关)→ 参数错误。
- 网络故障 → 报错。
- 退出码非 0 便于 agent 判断失败。
- 全程不打印 token。

## 13. 测试策略

- **单元**:`build_request` —— fast/expert/heavy × 源开关组合的 model/effort/tools 断言;「两源都关」报错。
- **单元**:`parse_response` + `render_markdown` —— 基于真实 `tests/fixtures/responses_search.json`:正文非空、来源提取且去重、Markdown 含「## 来源」与 URL;另造一个「无引用」样本验证省略来源段。
- **集成**:wiremock 模拟 `/v1/responses` 返回 fixture → `search_core` 产出预期 Markdown,并断言注入了 `Authorization: Bearer`。
- **冒烟(实现第一步,用真实 token)**:真实调用 `expert` + web+x,抓取完整返回存为 fixture;确认 multi-agent 模型支持 web/x 工具、`instructions`/`reasoning` 被接受。

## 14. 风险与待确认

- **Responses 返回结构**:文档未完全写明引用字段路径;靠第一步真实 fixture 锁定,解析器用防御式遍历降低漂移风险。
- **multi-agent + 工具**:`grok-4.20-multi-agent-0309` 是否支持 `web_search`/`x_search` 需冒烟确认;若不支持,`heavy` 档退化为 `grok-4.3` high effort 或仅多 agent 无工具(实现时据实调整并记录)。
- **`instructions` 字段**:若不被接受,改用 system 输入消息兜底。
- **成本**:`expert`/`heavy` 更慢更贵(更多工具调用 + token);Skill/文档里提示 agent 按需选档。
- **多语言**:靠 `instructions` 要求"用提问语言回答";若效果不稳,后续可加 `--lang`。
