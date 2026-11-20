# 2026-11-20 T3.3 单例入口与 activation token 端到端（M1 Batch 3）

- Commit: 待提交（T3.1/T3.2 仍在同一工作区，见「前置人工 gate」）
- 本地代码根: /data2/linuxrui
- Scope: 入口/退出契约闭合——单例 toggle、xdg-activation token
  获取→转发→注入、崩溃自愈、失焦可配置退出、binding 示例；不动
  D-Bus/Terminal adapter（T3.4）与数值表（T3.5）

## What & Why

M1 退出条件（§8）里入口/退出侧还差四件：单例 toggle/token 转发、
owner 崩溃/会话隔离、compositor binding 示例（禁 auto-repeat）、以及
「启动侧」的 token 获取（`launch-core` 已有 token 模型、spawn 已能注入
env，但从来没有人去**获取** token；§5.2 要求基于有效 serial、只注入
目标、不复用不缓存）。本批把这四件闭成端到端：

- `crates/m0-launcher/src/singleton.rs`（新，~330 行）——按
  ($XDG_RUNTIME_DIR, $WAYLAND_DISPLAY) 键控的 unix socket 单例
  （ADR 0006 #1：M1 无 session bus 依赖，D-Bus name 留给 T3.4 包装）。
  第二次调用把 `m0-toggle-1<TAB>intent<TAB>token-or--` 一行文本发给
  owner 后退出 0（不叠 surface）；bind EADDRINUSE → connect 探活：
  连上=转发，ECONNREFUSED=崩溃残留 socket → 删除重绑（自愈）。
  owner 侧 resolve 纯函数：toggle → 走 Esc 同款 `UiAction::Dismiss`
  （ImeGuard 组合态先提交，不绕过）；show → 去重 no-op；已在退出中
  → 丢弃（`SINGLETON_CLOSING_DEDUP`，toggle 风暴不能取消关闭/排队
  重开）。7 个单测锁 codec/路径净化/owner-forwarder/自愈/去重/真
  socket 收发。
- `crates/m0-launcher/src/activation.rs`（新，~250 行）——token 生命
  周期：Enter 时 `decide(manager, busy, serial)` 决定「基于 serial 申
  请新 token（park 400ms 等 done 事件，超期无 token 也启动）」或
  「带原因的 TOKEN_ABSENT」（headless 无键盘 → no-input-serial）。
  新 token/被转发 token 都进一次性 `TokenVault`（take 即消费，fresh
  优先，绝不复用/缓存）；注入只经目标子进程的 `Command::env`；
  日志只记长度不记值。done 事件仅写字段，由 tick 应用（顺带满足
  wayland.rs「handler 无副作用」约定 + 让 rustc dead-code 看得见整
  条链）。3 组单测锁 decide 全分支与 vault 一次性语义。
- `wayland.rs`/`seat.rs`——App 挂 `activation`/`seat`/
  `last_input_serial`/`singleton_owner`；keyboard enter/press 记录
  serial（token 申请绑定到触发它的那次输入）；可选绑定
  xdg-activation-v1（vendored wayland-protocols 0.32.9 staging，
  gate 0 已盘点）。
- `main.rs`——`--toggle`（UI 模式专用，`--query` 组合直接报错）与
  `--close-on-focus-loss`（默认关）；singleton 获取在 UI 启动前：
  转发即退出 0，owner 打通 `SINGLETON_OWNER_BOUND/STALE_RECOVERED`
  证据行；socket 失败降级为无单例运行，绝不阻塞启动。
- `ime.rs`——纯函数 `focus_loss(had, has, composing, close_on_loss)`：
  组合态失焦永远「先提交、popup 留下」（选项开着也不许因失焦误关，
  §6.1），干净失焦仅在选项开时 `FOCUS_LOSS_CLOSE` 退出。4 个单测锁
  迁移表。
- `docs/bindings/compositor-keybindings.md`（新）——sway
  `bindsym --release $mod+d exec m0-launcher --toggle` + labwc
  `<keybind>` 等价物 + auto-repeat 说明（sway 1.7 本就不重复绑定；
  应用侧串行去重是第二道闸）；harness F gate 检查该文件在位。

## Evidence

- `cargo fmt` / `cargo clippy --workspace --all-targets -D warnings` /
  `cargo test --workspace`：全绿（m0-launcher 81 测试，含 14 个新增）。
- harness `scripts/sway-headless-launcher.sh`：A–E 回归零改动通过 +
  新增 run F（常驻 owner → 第二次 `--toggle` 转发退出 0 + owner 走
  IME 安全关闭退出 0 + 第三次 `--toggle` 重开）与 run G（`kill -9`
  owner → 新调用 `SINGLETON_STALE_RECOVERED=1` 自愈重开；真实启动的
  token 证据：TOKEN_INJECTED⇔目标 env 文件含 XDG_ACTIVATION_TOKEN，
  或 TOKEN_ABSENT reason=… ⇔ env 文件不含，双向一致才过 gate）。
  明细见 `docs/verification/2026-11-20-t33-singleton-activation.md`。
- 平台限制（观察项）：headless sway 无键盘能力 → 无输入 serial →
  run G 走 TOKEN_ABSENT 路径；「token 是否真能授予焦点」待有真实键盘
  的 sway ≥1.8 harness（与 ADR 0005 #4 同批）。

## Non-goals（划走）

- D-Bus activation / `Terminal=true` adapter / `UnsupportedTerminal`
  诊断完整化 → T3.4（platform-data `desktop-startup-id` 依赖本轮
  token seam）。
- §9.3 数值 resource-limits 表、M0 遗留降级补证、clipboard 行 N/A
  落字 → T3.5（M1 收口评审）。
