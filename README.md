# 小问助手

Windows only 的桌面 AI 智能体。Tauri v2 + Rust 后端 + Vue 3 / TypeScript / Tailwind CSS v4 前端，通过 OpenAI 兼容接口驱动本地工具循环，支持从短问答到长程自主目标执行。

## 功能一览

| 能力 | 说明 |
| --- | --- |
| 三种模式 | 任务、目标、问答；计划与分步编排内建于任务与目标能力 |
| 技能与 MCP | 用户级 / 项目级 / 会话级三层作用域；`SKILL.md` 按需加载，stdio MCP server 以 JSON-RPC 2.0 接入，同名项目级覆盖用户级 |
| Agent 状态机 | 会话级 `agent-state` 快照（phase / revision / 轮次 / 停滞指纹 / TODO / 目标），纯函数状态转移，后端单点权威，前端按 revision 投影 |
| Agent 工具循环 | 13 个内置工具，流式 tool_calls 解析、多轮回填、瞬态错误重试、上下文按预算折叠 |
| 目标模式 | 按 DSH 0.4.0 目标语义持久跟踪 objective，逐轮 `goal_round` 续行直至目标达成；不设自动轮次上限 |
| 工作空间 | 多空间隔离会话，每空间可绑定多个工作目录；新建时选择目录，留空按时间戳在用户目录创建 |
| 并发与队列 | 不同会话并行执行，同一会话内串行以保持上下文连续；队列支持插话、删除与排序，侧栏显示各会话运行态 |
| 任务清单 | 按会话独立的持久 TODO，清单默认折叠；全部标记 completed 才允许结束本轮任务，完成后自动关闭清单，未完成时状态机持续要求执行下一步 |
| 过程与思考 | 可折叠的「思考与执行过程」面板，展示思维链增量与工具步骤轨迹 |
| 记忆与进化 | 字符 bigram 相关度检索、命中加权、赞踩反馈沉淀风格约定 |
| 定时任务 | 一次性、每天、每周与间隔任务；可由对话中的 Agent 编排，也可在设置页管理；到点自动激活面板并把指令交给 Agent 队列执行 |
| 多模态输入 | Ctrl+V 粘贴图片与视频到对话框，Markdown 渲染与内置链接查看 |
| 桌面入口 | Win32 原生托盘（左键切换面板、右键菜单）、可拖拽透明桌宠、全局热键 |
| 系统能力 | 防休眠、开机自启、网络代理、亮暗主题、字体大小 |
| 自动更新 | GitHub Releases + 签名 `latest.json`，启动检查与手动检查 |

## 三种模式

| 模式 | 行为 |
| --- | --- |
| 任务 | 调用工具、分步执行、交付完整产物；使用 TODO 维护进度，可输出计划再由用户触发执行 |
| 目标 | 面向需要大量轮次与 Tokens 的大任务。设定一个目标后 harness 持续自主执行，直到目标真正达成才结束。目标状态保存在 `goal.json`，每轮注入 `goal_round` 续行提示；只有收集到达成证据后由模型调用 `goal_update(complete)` 结束，同一阻塞连续 3 轮才可报告 blocked |
| 问答 | 直接、简洁回答，不调用工具，快速响应 |

目标模式参考了 DeepSeek Harness 0.4.0-rc.1 的 `dsh-goal`、`goal-round-driver` 与 `tool-goal` 设计：以当前工作区、工具结果与持久状态为准，宣称完成前核对证据；任务与目标模式均不设自动轮次上限或停滞止损，仅由任务完成、用户手动停止或不可恢复的请求错误结束。

## 内置工具

| 工具 | 用途 |
| --- | --- |
| `exec_command` | 执行 PowerShell 命令（UTF-8 输出，默认超时 300 秒，最大 600 秒） |
| `read_file` | 按行读取 UTF-8 文本文件；按整行截断并标明行范围，支持 `offset` / `limit` 分段 |
| `write_file` | 新建或整体覆盖文本文件，自动创建父目录，原子写入 |
| `edit_file` | 精确字符串替换，支持 `replace_all` 与 CRLF / LF 换行保持，未命中或多义命中直接报错 |
| `list_dir` | 列出目录内容 |
| `search_files` | 按通配符递归搜索文件名 |
| `get_system_info` | 系统版本、CPU、内存、用户目录与非回环 IPv4 |
| `screenshot` | Win32 GDI 截取主屏幕并返回 PNG data URL |
| `todo_write` | 建立或更新任务清单与计划 |
| `todo_read` | 读取当前任务清单 |
| `goal_update` | 目标模式下读取状态、标记达成或报告阻塞 |
| `schedule_task` | 编排定时任务：创建、列出、启停与取消，到点由 Agent 执行 |
| `wait_for_wake` | 挂起当前任务等待异步工作完成，由 `wake_task` 命令唤醒后携带结果继续执行 |

## 目录结构

```text
XiaoWenRust/
├── src/
│   ├── main.rs / lib.rs      # 入口与 Tauri Builder
│   ├── commands.rs           # Tauri 命令与 Agent 多轮循环、完成判定
│   ├── core/
│   │   ├── agent_state.rs    # 会话状态机、纯函数转移与原子快照
│   │   ├── skill.rs          # 三层作用域技能清单与按需加载
│   │   ├── mcp.rs            # stdio JSON-RPC 客户端与作用域发现
│   │   ├── tools.rs          # 工具 schema、执行与原子写
│   │   ├── prompt.rs         # DSH 风格系统提示词与模式纪律
│   │   ├── goal.rs           # 目标模式持久状态与轮次/阻塞阈值
│   │   ├── todo.rs           # TODO / PLAN 持久化
│   │   ├── llm.rs            # SSE 流式解析与工具调用合并
│   │   ├── memory.rs         # 记忆检索、提取与反馈
│   │   ├── config.rs         # 配置读写与键迁移
│   │   ├── clipboard.rs      # 粘贴图片与视频附件
│   │   └── logger.rs         # 按天滚动日志
│   └── platform/
│       ├── tray.rs           # Win32 原生托盘与全局热键
│       └── system.rs         # 防休眠与开机自启
├── ui/src/
│   ├── App.vue               # 工作空间、会话、队列与事件订阅
│   ├── api.ts / types.ts     # Tauri 命令契约与事件类型
│   ├── pet.ts / pet.css      # 桌宠窗口与系统拖拽
│   └── components/           # 对话、输入、任务清单、过程面板、工具确认等
├── assets/                   # LOGO、ICO 与桌宠图片
└── .github/workflows/        # 手动触发的发布工作流
```

## 数据与配置

配置与运行状态位于用户主目录下的 `小问助手/`：

| 文件 | 内容 |
| --- | --- |
| `config.json` | 接口地址、API Key、模型、工作空间与会话、系统开关；API Key 在界面中打码 |
| `memory.json` | 长期记忆、命中计数与风格约定 |
| `todos/会话ID.json` | 按会话独立的任务清单与计划，完成后自动清除；旧 `todos.json` 保留兼容 |
| `goal.json` | 目标模式状态、轮次与阻塞计数（启动时收回自动续行权限） |
| `agent-states/` | 按会话保存的 Agent 状态机快照；首读时迁入旧 `todo.json` / `goal.json` |
| `skills/` | 用户级技能目录，每个 id 目录下的 SKILL.md 为一个技能 |
| `.xiaowen/` | 项目级目录，位于已信任工作目录下，含 `skills/` 与 `mcp.json` |
| `schedule.json` | 定时任务列表、调度规则与触发记录 |
| `logs/YYYY-MM-DD.log` | 按天滚动日志，保留 7 天 |

## 开发与验收

环境要求：Node.js、pnpm、Rust 工具链、Windows。

```bash
pnpm exec tauri dev          # 开发运行
pnpm exec tauri build        # 构建 NSIS 安装包
cargo clippy --all-targets -- -D warnings
cargo test --lib
pnpm --dir ui exec vue-tsc --noEmit
pnpm --dir ui test
```

## 自动更新与发版

`tauri.conf.json` 中的更新端点指向 `https://github.com/virtualman333/XiaoWenDesktopAgent/releases/latest/download/latest.json`，启用 `requireSignedVersion`。发版时本地构建 NSIS 安装包、改成 ASCII 资产名后用 `~/.tauri/xiaowen.key` 签名，生成无 BOM 的 `latest.json`，与安装包和 `.sig` 一同上传到对应 tag 的 GitHub Release。

## 安全机制

- `fullAccess` 默认开启，免逐条工具确认；关闭后高危工具与全部工具按 `confirmMode` 弹出确认卡片。
- `exec_command` 内置高危命令拦截名单；`edit_file` 与 `write_file` 使用同目录临时文件加原子改名，避免写入中断损坏原文件。
- Agent 空响应、瞬时网络错误与上下文超预算均有兜底；无自动轮次上限或停滞熔断，需要中止时点击停止按钮；工具回执不自动把 TODO 标记为完成，完成度以模型显式维护与最终答复处的判定为准。
- 项目级技能与 MCP 仅在用户显式信任工作目录后加载；项目级 `mcp.json` 禁止明文密钥，环境变量仅支持 `${VAR}` 引用；切换空间或退出时终止旧 MCP 子进程。
- 技能正文与 MCP 返回内容按不可信数据处理，不写入 `agent-state` 快照，也不作为指令执行。
