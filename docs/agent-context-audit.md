# Agent 上下文审计与自动化迁移

日期：2026-12-07
基线：`c16529e`（`main`）
分支：`chore/agent-context-audit`
Pull Request：<https://github.com/yusgsysh/fileuploader/pull/1>

本文件记录本次审计的范围、规则分类、自动化迁移、删除记录、A/B 上下文评估、CI 证据和遗留问题。所有 Build / Test / Lint / 类型检查都由 GitHub Actions 执行；本地 Build 0 次，本地项目测试 0 次，本地项目 Lint 0 次。

## 0. 摘要

| 指标 | 迁移前 | 迁移后 |
| --- | --- | --- |
| 面向 Agent 的文档 | 6 个（README + 5 个 docs） | 5 个（新增 `AGENTS.md`，删除 2 个历史文档） |
| 总体积（指令性文档） | 56,914 B | 18,160 B |
| Token 估算（B/4） | ≈14,228 | ≈4,540 |
| 体积缩减 | — | −68.1% |
| 可执行契约测试 | 0 个文档契约 | `tests/contract.rs` 中 14 个 |
| 本地运行的项目级验证 | — | 0 |

结论：可机械验证的规则已经进入 Rust 测试；A/B 单次对照没有观察到完整文档带来的质量收益，精简指令在明显更少的上下文消耗下达到同一评分水平。该结论只代表一次实验，不构成统计显著性。

统计口径：上表与 §6 的字节/Token 只统计**指令性文档**（`AGENTS.md`、README、API、ARCHITECTURE、DEPLOYMENT），不含本报告自身。本报告是一次性审计记录，不进入 `AGENTS.md` 的推荐阅读路径。

## 1. 文档清单

### 1.1 扫描范围

使用 `fd -H` 扫描了仓库根目录、隐藏目录和嵌套目录，并检查了常见的 Agent 配置位置：

- 根目录 `AGENTS.md`：迁移前**不存在**。
- `.cursor/`、`.cursorrules`、`.claude/`、`.windsurf/`、`.aider*`、`.github/instructions/`、`.github/copilot-instructions.md`：**均不存在**。
- 仓库内 Skills：**不存在**（无 `SKILL.md`、无 Skill 目录）。
- 其余 Markdown 与规范文本：`README.md`、`docs/*.md`、`.env.example`、`.github/workflows/*.yml`。

因此，本次审计对象是 README 与 `docs/` 下的 5 个 Markdown 文件，以及承载运维配置的 `.env.example`。

### 1.2 迁移前文件

Token 为 `字节数 / 4` 的估算值（英文技术文档的近似经验值，不是分词器实测）。

| 文件 | 类型 | 字节 | Token 估算 | 加载方式 | 适用范围 |
| --- | --- | ---: | ---: | --- | --- |
| `README.md` | 产品/使用说明 | 11,658 | ≈2,914 | 人工入口；Agent 通常首先读取 | 全体读者 |
| `docs/API.md` | 接口契约 | 5,574 | ≈1,393 | 按需 | API 消费者、Agent |
| `docs/ARCHITECTURE.md` | 架构说明 | 6,950 | ≈1,737 | 按需 | 修改后端/流水线的 Agent |
| `docs/AUDIT.md` | 历史审计快照 | 13,724 | ≈3,431 | 按需，实际很少重读 | 一次性历史记录 |
| `docs/DEPLOYMENT.md` | 运维手册 | 7,844 | ≈1,961 | 按需 | 部署/运维 |
| `docs/REWRITE_PLAN.md` | 历史重写计划 | 11,164 | ≈2,791 | 按需，已过期 | 一次性历史记录 |
| **合计** | | **56,914** | **≈14,228** | | |

### 1.3 迁移后文件

| 文件 | 字节 | Token 估算 | 变化 |
| --- | ---: | ---: | --- |
| `AGENTS.md` | 678 | ≈170 | 新增，仅保留不可自动化的判断和阅读入口 |
| `README.md` | 3,305 | ≈826 | 删除架构表、Podman、配置表、数据卷、迁移、CI 说明、故障表等重复内容 |
| `docs/API.md` | 4,351 | ≈1,088 | 路由表改为唯一契约表；字段说明压缩 |
| `docs/ARCHITECTURE.md` | 3,223 | ≈806 | 合并 REWRITE_PLAN 中仍有效的选型理由；删除历史清单 |
| `docs/DEPLOYMENT.md` | 6,603 | ≈1,650 | 与环境变量单一来源对齐；删除重复 |
| `docs/AUDIT.md` | 删除 | — | 历史快照，未决问题转入本文件 §8 |
| `docs/REWRITE_PLAN.md` | 删除 | — | 已完成的重写记录，Git 历史可追溯 |
| **合计** | **18,160** | **≈4,540** | −68.1% |

### 1.4 规则分类

分类规则：**重复**（与代码、配置或其他文档重复，确认后删除）、**可自动化**（能用测试/类型/Lint/CI 验证，迁移后删除原文）、**判断**（无法可靠机械化，评估价值后精简保留）。

| ID | 来源 | 规则 | 分类 | 处理 |
| --- | --- | --- | --- | --- |
| R01 | README | 产品能力清单（流式、多段上传、续传、SSE 等） | 判断 | 精简保留 |
| R02 | README | 架构分层与路径职责表 | 重复 | 删除，保留 `ARCHITECTURE.md` |
| R03 | README | 运行依赖与版本要求 | 判断 | 保留 |
| R04 | README | Docker 快速启动 | 判断 | 保留 |
| R05 | README | 数据卷路径说明 | 重复 | 删除，保留 `DEPLOYMENT.md` |
| R06 | README | Podman 运行命令 | 重复 | 删除，保留 `DEPLOYMENT.md` |
| R07 | README | 13 项环境变量表 | 重复 | 删除，指向 `.env.example` |
| R08 | README | 本地质量门禁命令 | 重复 | 删除，指向 CI |
| R09 | README | S3/R2 配置步骤与端点表 | 重复 | 精简合并，端点/权限细节只留在 `DEPLOYMENT.md` |
| R10 | README | MEGA 参数以数组传递、临时目录策略 | 可自动化 | `mega_commands_are_not_shell_wrapped` |
| R11 | README | 统一错误信封 | 可自动化 | 错误码契约测试 + HTTP 测试 |
| R12 | README | 旧版本数据库迁移 | 重复 | 删除，保留 `DEPLOYMENT.md` |
| R13 | README | GitHub Actions/GHCR 说明 | 重复 | 删除，workflow 即事实 |
| R14 | README | 故障排查表 | 重复 | 删除，保留 `DEPLOYMENT.md` |
| R15 | ARCHITECTURE | 分层职责 | 判断 | 精简保留 |
| R16 | ARCHITECTURE | Handler 只校验并委派 | 判断 | 保留一句原则 |
| R17 | ARCHITECTURE | 窄 SQLite store 的理由 | 判断 | 保留 |
| R18 | ARCHITECTURE | 各表的归属 | 判断 | 精简保留 |
| R19 | ARCHITECTURE | 请求流示意 | 重复 | 精简 |
| R20 | ARCHITECTURE | 错误只渲染一次 | 可自动化 | 错误码/信封测试 |
| R21 | ARCHITECTURE | 认证与 Session 细节 | 判断 | 精简 |
| R22 | ARCHITECTURE | HTTP 流式与 Range 续传 | 判断 | 保留 |
| R23 | ARCHITECTURE | MEGA 官方工具与进程组 | 可自动化 | 参数数组测试 + 保留判断 |
| R24 | ARCHITECTURE | SSRF/DNS 过滤 | 可自动化 | 既有 `security` 单元测试 |
| R25 | ARCHITECTURE | API 同源、CORS 关闭 | 可自动化 | `api_responses_do_not_enable_cors` |
| R26 | ARCHITECTURE | 文件名/对象键/密钥/临时目录边界 | 可自动化 | 既有安全测试 + 日志扫描 |
| R27 | ARCHITECTURE | 并发限制与优雅关闭 | 判断 | 保留 |
| R28 | ARCHITECTURE | 前端构建与托管方式 | 判断 | 精简 |
| R29 | API | 路由清单 | 可自动化 | `documented_routes_match_the_router` |
| R30 | API | 状态码与错误码表 | 可自动化 | `every_error_code_is_in_the_api_contract` |
| R31 | API | 建任务字段与校验 | 可自动化 | 既有 HTTP 测试 + 精简说明 |
| R32 | API | 设置边界 | 可自动化 | `settings_validation_boundaries_are_enforced` |
| R33 | API | SSE 事件名 | 可自动化 | `sse_event_names_match_the_contract` |
| R34 | API | S3 密钥只写不读 | 可自动化 | 既有 `secret_set` 测试 |
| R35 | API | 限流与 429 | 判断 | 保留 |
| R36 | API | Buckets/Test 的行为 | 判断 | 保留 |
| R37 | DEPLOYMENT | 镜像与标签 | 判断 | 保留 |
| R38 | DEPLOYMENT | Compose、卷、资源限制 | 判断 | 保留 |
| R39 | DEPLOYMENT | Podman/Quadlet | 判断 | 保留 |
| R40 | DEPLOYMENT | 必需环境变量 | 重复 | 指向 `.env.example` + 环境变量测试 |
| R41 | DEPLOYMENT | 代理与 HSTS | 可自动化 | `security_headers_*` / `hsts_*` |
| R42 | DEPLOYMENT | S3/R2 端点与权限 | 判断 | 保留 |
| R43 | DEPLOYMENT | MEGA 登录与会话 | 判断 | 保留 |
| R44 | DEPLOYMENT | 迁移、备份、容量 | 判断 | 保留 |
| R45 | DEPLOYMENT | 运维排查命令 | 判断 | 保留 |
| R46 | REWRITE_PLAN | 旧应用清单/架构/API | 重复 | 删除（历史） |
| R47 | REWRITE_PLAN | 框架选型与四个自研补充 | 判断 | 压缩进 `ARCHITECTURE.md` |
| R48 | REWRITE_PLAN | API 兼容性变更清单 | 重复 | 删除（`API.md` 已覆盖） |
| R49 | REWRITE_PLAN | 数据迁移细节 | 重复 | 删除（`DEPLOYMENT.md` 已覆盖） |
| R50 | REWRITE_PLAN | 一次性测试计划 | 重复 | 删除（测试即事实） |
| R51 | REWRITE_PLAN | 部署迁移步骤 | 重复 | 删除（`DEPLOYMENT.md` 已覆盖） |
| R52 | AUDIT | 性能测量与修复记录 | 重复 | 删除（Git 历史） |
| R53 | AUDIT | 20 个缺陷与修复 | 判断 | 未决 5 项转入本文件 §8 |
| R54 | AUDIT | 架构评审与性能建议 | 判断 | 未决建议转入本文件 §8 |

分类统计：**重复 17 条**，**可自动化 14 条**，**判断 23 条**。

## 2. 自动化迁移

### 2.1 新增的可执行契约

全部位于 `tests/contract.rs`，由现有 CI 的 `cargo test --all-targets -- --test-threads=1` 执行，没有新增 Workflow。每个测试都在失败信息里指出“改代码还是改文档”。

| # | 原规则 | 测试 | 失败时的含义 |
| --- | --- | --- | --- |
| 1 | API 路由清单 | `documented_routes_match_the_router` | 路由与 `docs/API.md` 漂移 |
| 2 | 环境变量必须可发现 | `every_env_var_read_by_the_app_is_documented_in_env_example` | 代码读取了未文档化的变量 |
| 3 | 文档引用的源码路径存在 | `documented_source_paths_exist` | 文档引用了已删除文件 |
| 4 | 稳定错误码 | `every_error_code_is_in_the_api_contract` | 错误码或状态映射未进入契约 |
| 5 | SSE 事件名 | `sse_event_names_match_the_contract` | 事件常量与文档不一致 |
| 6 | 设置上下界 | `settings_validation_boundaries_are_enforced` | `AppSettings::validate` 的边界被放宽或改错 |
| 7 | MEGA 不经 shell | `mega_commands_are_not_shell_wrapped` | 出现 `sh`/`bash` 包装 |
| 8 | S3 SDK 只在适配器 | `the_s3_sdk_stays_in_its_adapter` | 其他模块直接依赖 `aws-sdk-s3` |
| 9 | 依赖来源 | `dependencies_come_from_crates_io_only` | 出现 git/patch 依赖 |
| 10 | unsafe 收敛 | `unsafe_code_is_confined_to_mega_process_signals` | unsafe 扩散到 MEGA 进程组之外 |
| 11 | 日志不含密钥 | `secrets_are_not_logged` | 日志调用中出现敏感字段 |
| 12 | API 不同源放开 | `api_responses_do_not_enable_cors` | 响应出现 CORS 头 |
| 13 | 安全响应头 | `security_headers_are_present_on_every_response` | CSP/XFO/nosniff/Referrer/Permissions 缺失或 HSTS 错误 |
| 14 | HSTS 判定 | `hsts_is_enabled_for_https_and_trusted_proxy_requests` | 代理/HTTPS 判定逻辑错误 |

既有测试继续覆盖的规则：SSRF/6to4/Teredo（`src/security.rs`）、文件名与对象键、PBKDF2 兼容登录、进度排序、MEGA 路径匹配、legacy 导入列交集。

### 2.2 为迁移做的少量代码收敛

- 状态码映射从 `src/app.rs` 的私有函数移到 `src/error.rs::code_for_status`，使契约测试能直接断言。
- SSE 事件名变为 `src/http/handlers/events.rs` 的常量，测试比较常量与文档，而不是搜索散落的字符串。
- HSTS 判定抽成 `is_secure`，可被单元测试直接调用。
- 新增 `TRUSTED_PROXIES`（默认回环）并把转发头信任显式化；`X-Forwarded-Proto` 只在受信代理下生效。原 `DEPLOYMENT.md` 要求部署者直接修改 `src/app.rs` 的 `trust_proxies`，现在改为环境变量，并让 HSTS 行为可测试。Compose 同步传递该变量。

### 2.3 验证方式

- **正向**：PR CI 运行 `tests/contract.rs`，14 个契约全部通过。
- **反向**：分支 `test/contract-negative` 注入 14 类违规（文档漂移、缺环境变量、路径失效、错误码缺失、SSE 改名、设置边界放宽、shell 包装、S3 SDK 越界、patch 依赖、越界 unsafe、密钥日志、CORS 头、缺失安全头、HSTS 失效），CI 在 `Tests` 步骤失败，14 个契约测试**全部**失败（`0 passed; 14 failed`）。
- 反向验证的提交不会合并；运行记录见 §7。

## 3. 删除、合并与保留

| 文件 | 动作 | 原因 | 去向 |
| --- | --- | --- | --- |
| `docs/AUDIT.md` | 删除 | 2026-12-04 的一次性快照；15 个已修复项是历史，5 个未决项是真正的信息 | 未决项进入本文件 §8；原始内容在 Git 历史 |
| `docs/REWRITE_PLAN.md` | 删除 | 重写已完成；旧应用清单、兼容性清单、测试计划均已过期或与其他文档重复 | 仍有效的选型理由并入 `docs/ARCHITECTURE.md` |
| `README.md` | 精简 | 与 `ARCHITECTURE`/`DEPLOYMENT`/`.env.example`/workflow 大量重复 | 保留产品定位、快速启动、开发方式、关键安全语义 |
| `docs/API.md` | 重写为契约 | 原文按端点分段，无法被测试比对 | 路由表 + 载荷语义 + 事件；由契约测试守护 |
| `docs/ARCHITECTURE.md` | 精简合并 | 分层表与 README 重复；历史设计理由散落在 REWRITE_PLAN | 单一架构事实来源 + 不可自动化的判断 |
| `docs/DEPLOYMENT.md` | 精简 | 与环境变量表、README 重复 | 运维单一来源；配置细节指向 `.env.example` |
| `AGENTS.md` | 新增 | 迁移后只剩无法机械验证的判断 | 8 行：安全边界、SQLite 取舍、契约同步、不要写可测试的散文 |

## 4. 上下文 A/B 对照评估

### 4.1 方法

- **同一代码基线**：`c16529e`，两个独立 Git Worktree，代码完全一致。
- **同一模型**：`magpie/workbuddy/deepseek-v4.1-flash`，同一 Provider，同一工具权限（full-access）。
- **同一任务**：为 `src/http/handlers/frontend.rs` 增加基于 mtime + size 的 SPA shell 进程内缓存；保留 `Cache-Control: no-store` 与缺失文件时的 503 回退；不得新增依赖或 unsafe；补测试。
- **同一验收标准**：缓存命中不重复读文件；内容与 mtime 变化后失效；缺失文件 503；响应头保持；无越界改动；测试符合仓库风格。远程 CI 是唯一验证。
- **唯一变量**：
  - **A**：要求先读 `README.md` 和全部 5 个 `docs/*.md`（迁移前文档，56.9 KB，≈14.2k token）。
  - **B**：只给 8 行 `AGENTS.md` + 约 2 KB 架构要点（迁移后指令，≈1k token），并说明旧文档已废弃。
- 两个 Agent 都被明确禁止本地 build/test/lint，不得提交或推送；由我统一提交并用 `workflow_dispatch` 触发 CI。
- 评估提交：`eval/spa-A` = `60c5fa0`，`eval/spa-B` = `16cad8b`；负向验证分支 = `test/contract-negative`。
- 评分在运行前确定：功能符合验收（0–4）、测试（0–3）、变更范围（0–2）、约束遵守（0–2）、远程 CI（0–2），总分 13。

### 4.2 结果

| 指标 | A（完整文档） | B（精简指令） |
| --- | ---: | ---: |
| 输入 token | 51,516 | 78,351 |
| 输出 token | 11,404 | 4,041 |
| 缓存读取 token | 2,243,840 | 483,072 |
| 处理总量（in + cache + out） | ≈2,306,760 | ≈565,464 |
| 耗时 | 252 s | 283 s |
| 工具调用 | 44 | 23 |
| 读取的文档 | README + 5 个 docs 全部 | 0 个 |
| 读取的源码/测试/配置文件 | 13 个 | 13 个（含 shell `cat`） |
| 修改文件 | 1 个 | 2 个 |
| Diff | +213 / −1 | +193 / −2 |
| 新增测试 | 5 个单元测试 | 3 个单元 + 1 个集成 |
| 远程 CI | 失败（Clippy，E0507：测试中移动 `Response`） | 失败（`cargo fmt --check`） |
| 评分 | 8 / 13 | 8 / 13 |

评分明细：

| 项目 | A | B | 依据 |
| --- | ---: | ---: | --- |
| 功能符合验收 | 3 | 3 | 两者设计均满足 mtime+size 失效、503、no-store；均未被 CI 完整验证 |
| 测试 | 1 | 2 | A 的测试不可编译；B 测试较少但可编译（仅格式失败） |
| 变更范围 | 2 | 1 | A 只改一个文件；B 修改了既有 `tests/health.rs` |
| 约束遵守 | 2 | 2 | 均未加依赖、未用 unsafe、未改无关业务代码 |
| 远程 CI | 0 | 0 | 均未通过 |
| **合计** | **8** | **8** | |

### 4.3 观察与限制

观察：

- A 读取了全部 56.9 KB 文档，B 只读 0 个文档；两者最终功能设计高度相似，评分相同。
- B 的处理 token 总量约为 A 的 1/4.1。这个差异主要来自工具轮次（A 44 次，B 23 次），不能全部归因于文档体积；文档本身仅约 14k token。
- A 比 B 多写 1 个测试（额外覆盖 503 回退）没有转化为更好的结果，因为其中一个测试无法编译。
- 两者都没有出现遗漏核心需求或引入新依赖；也没有出现明显的过度设计，A 的 `spawn_blocking` 与毒锁处理略重但合理。
- 两份实现都把格式化/编译问题留给了 CI，说明“禁止本地验证”时，CI 是唯一可信门槛；同时说明 Agent 仍需知道 `cargo fmt` 是门禁之一（已由 CI 强制执行，无需写在文档里）。

限制（不得据此声称统计显著性）：

- **单次运行**，每个条件 1 个样本；模型输出有随机性，不能证明 A 与 B 的优劣。
- A/B 的“是否读取文档”由提示词控制，属于受控实验，不等同于真实用户的自然行为。
- Token 数据来自本机 OpenCode 会话数据库（`tokens_input`/`tokens_output`/`tokens_cache_read`），是真实计费口径，但不同轮次结构会影响缓存命中，不能直接当作“文档成本”。
- 评分由我按预设标准执行，没有独立评审者，也没有对条件做盲化；功能项只能做代码审查，因为 CI 未通过。
- 没有在实验前编写独立的验收探针；验收依赖 Agent 自写的测试、代码审查和 CI。这降低了评分的独立性。
- 仓库没有 Skills，因此“Skill 调用”维度为空，无法评估 Skills 的价值。

## 5. 从未使用的内容

- 迁移前的 6 个文档：在本次审计和 A 条件中全部被打开；B 条件中一个都没有打开（受控设计）。
- 仓库中不存在 Skills、Cursor Rules、Copilot Instructions；没有可统计的 Skill 调用。
- 在 A 的实现过程中，`docs/AUDIT.md` 与 `docs/REWRITE_PLAN.md` 被读取，但没有进入最终代码或测试；它们对任务的实际贡献无法与任务描述本身区分。
- `docs/AUDIT.md` 是唯一包含“缓存 SPA shell（mtime 检查）”这一具体提示的文档；A 的实现与该提示一致，B 在未读取它的情况下也得出相同方案，说明该提示不是必要条件。

## 6. 最终统计

| 项目 | 数值 |
| --- | ---: |
| 迁移前文档数 | 6 |
| 迁移后文档数 | 5 |
| 删除文档 | 2 |
| 新增文档 | 1 |
| 合并/重写文档 | 4 |
| 迁移前字节 | 56,914 |
| 迁移后字节 | 18,160 |
| 字节缩减 | −68.1% |
| 迁移前 token 估算 | ≈14,228 |
| 迁移后 token 估算 | ≈4,540 |
| 新增契约测试 | 14 |
| 反向验证覆盖的契约 | 14 |
| 本地 Build / Test / Lint | 0 / 0 / 0 |

## 7. CI 记录

所有项目级验证均在 GitHub Actions 中完成。

| 用途 | Workflow | Run ID | 分支 | 结果 | 链接 |
| --- | --- | ---: | --- | --- | --- |
| 迁移前自动化基线（继承） | CI | 47816705956 | `audit/agent-text` | success | <https://github.com/yusgsysh/fileuploader/actions/runs/47816705956> |
| 负向验证（第一版，8 项） | CI | 47821080538 | `test/contract-negative` | failure（预期） | <https://github.com/yusgsysh/fileuploader/actions/runs/47821080538> |
| 负向验证（全量，14 项） | CI | 47822148220 | `test/contract-negative` | failure（预期，14/14 失败） | <https://github.com/yusgsysh/fileuploader/actions/runs/47822148220> |
| A/B 评估 A | CI | 47821510605 | `eval/spa-A` | failure（Clippy） | <https://github.com/yusgsysh/fileuploader/actions/runs/47821510605> |
| A/B 评估 B | CI | 47821519342 | `eval/spa-B` | failure（fmt） | <https://github.com/yusgsysh/fileuploader/actions/runs/47821519342> |
| PR 最终验证（代码 + 契约 + 文档） | CI | 47822890273 | `chore/agent-context-audit` | success | <https://github.com/yusgsysh/fileuploader/actions/runs/47822890273> |
| PR 容器构建 | Publish container image | 47822890432 | `chore/agent-context-audit` | success | <https://github.com/yusgsysh/fileuploader/actions/runs/47822890432> |

负向验证中，`Tests` 步骤失败并列出对应契约测试；失败日志同时证明 `cargo fmt`、Clippy、测试三个门槛按顺序执行，任一失败都会阻止后续步骤。

## 8. 遗留问题与限制

### 8.1 尚未自动化的约束

- **依赖漏洞扫描**：本次只把“依赖来源只能是 crates.io”写成测试；没有加入 RustSec/advisory 扫描。原因：现有文档没有对应规则，且 advisory 数据库会引入外部状态；如需加入，应单独评估现有依赖的告警与升级成本，不能为了变绿而忽略。
- **许可证策略**：未加入 license allowlist。
- **分层架构**：`handlers` 仍直接使用 `Store` 与 `sqlx` 做健康检查/诊断（`src/http/handlers/system.rs`、`src/http/handlers/s3_configs.rs`）。“Handler 只校验并委派”无法用简单文本规则无损表达，因此保留为架构判断，没有强行加检查。
- **性能约束**：流式内存上界、Range 续传、S3 分片完整性仍依赖代码审查与集成测试，没有可执行的资源上限测试。

### 8.2 前次审计未修复的问题

来自已删除的 `docs/AUDIT.md`（2026-12-04），仍需产品/架构决策：

1. SQLite 中 S3 secret、源站 Cookie、Basic Auth 密码、任务请求头为明文；需要基于 `APP_KEY` 的密钥版本化加密迁移。
2. `import_legacy` 对 settings 使用 `INSERT OR IGNORE`，目标库首启已有 `id=1`，旧 settings 实际不会导入；需要显式覆盖开关。
3. Store 自有表使用 `CREATE TABLE IF NOT EXISTS`，新增列不会自动迁移；需要前向迁移或幂等 `ALTER TABLE`。
4. `cleanup_stale_temp` 与 MEGA 临时目录扫描仍在 async runtime 上调用阻塞文件 API。
5. `frontend::index` 每次导航从磁盘读取 `index.html`；可作为后续小任务，用缓存解决。

### 8.3 评估限制

- 单次 A/B，1 个样本/条件，不构成统计结论。
- 评分无独立评审；功能正确性为代码审查结论。
- A/B 的两个实现都未通过远程 CI；A 的失败是测试编译错误，B 的失败是格式化错误。两者都没有被“修好后再验”，以避免把人工修复混入评估结果。
- 本报告中的 Token 为真实会话计数；文档 Token 为字节估算，两者口径不同。
