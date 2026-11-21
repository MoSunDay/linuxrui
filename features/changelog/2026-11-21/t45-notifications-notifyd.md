# 2026-11-21 T4.5 org.freedesktop.Notifications 服务端 + 通知弹窗（M2 Batch 2）

- Commit: 本批（`v0.9.4-t45`）
- Scope: `notify_model.rs`、`notify_model_tests.rs`、`notifyd.rs`、
  `notifyd_iface.rs`、`notify_launch.rs`、`render.rs`（notify 绘制/
  布局/命中）、`popup.rs`（BelowRightEdge）、`state.rs`、`main.rs`
  （`--notify-only`）、`lifecycle.rs`（effect_token）、
  `m2-notify-client`、`sway-headless-m2.sh` notify 段、
  `m2-harness-lib.sh`（公共审计库，自 harness 脚本拆出）

## What & Why

- 计划 §6.5 通知行契约：Notifications 1.2 服务端子集——Notify/
  CloseNotification/GetCapabilities/GetServerInformation +
  NotificationClosed/ActionInvoked 信号，`zbus(header)` 的
  `hdr.sender()` 承载所有权判定；DoNotQueue 请求名，**已有 owner
  时不抢名、不双弹窗**，降级为 `NOTIFYD_NAME_TAKEN owner=` 诊断。
- 纯存储 `NotifyModel`（全部边界在模型层裁决）：summary 160B /
  body 640B 截断（省略号计入上限）、动作 3 对、全局 8 条
  （LRU 逐出发 reason=4）、每 sender 4 条（超额 RateDrop）、
  expire -1→5s 默认 / 0→永不过期 / 上限 60s；verdict 逐条落
  `NOTIFY_*` token，供 harness 断言。
- sender 所有权：仅 owner 可替换（保 id）与关闭（reason=3）；
  外来替换铸新 id 且原行保留；外来关闭拒绝且无信号；一次性
  客户端退出后通知存续（无 close-on-vanish）。
- 动作→应用激活：`default` 动作键 + `hints["desktop-entry"]`
  basename → XDG 数据根解析 → launch-core 计划 → 直启（拒绝
  非 Application/无 Exec/DBusActivatable/Terminal 项，可诊断）。
- 弹窗：Top|RIGHT 第二 layer surface（bar 下、贴右缘），卡式
  绘制（1px ACCENT 边框、summary scale3、body 逐词换行限 3 行、
  动作行 DIM + 悬停整行 ACCENT 带），指针 Motion→hover、Press→
  动作调用或点击关闭；仅尺寸变化时重建 surface。
- `--notify-only` 模式（ADR 0009）：无合成器的总线激活降级为
  纯服务；空模型即起 grace 时钟，窗内请求 `exit-revoked` 重置，
  空闲 10s `exit=grace-elapsed` 退出（exit 0）；kill -9 后名字
  随连接释放，重启即重活化。
- harness：`m2-notify-client`（一进程=一稳定 sender 的脚本化
  调用方 + 信号监视）、busctl 单发独立 sender、notify 段 11 场景
  （像素/令牌/信号/进程四维断言）；公共审计函数拆入
  `m2-harness-lib.sh`（tasklist/sni/menu 段回归全绿）。
- M4 延后：锁定/解锁时的通知隐私遮蔽需可信锁屏适配器，随 M4
  gate 落地（计划 §6.5），T4.6 收尾文档记录。

## Evidence

- `docs/evidence/0014-t45-notify/`（notify 段 14 截图 + summary +
  三端日志 + busctl 逐出记录 + marker；tasklist/sni/menu/T2.2
  回归 summary + verdict）
- `docs/verification/2026-11-21-t45-notifications.md`（23 行矩阵
  全 PASS）
- `cargo test -p m0-panel` 77 绿；tasklist/sni/menu 段与 T2.2
  回归 PASS
