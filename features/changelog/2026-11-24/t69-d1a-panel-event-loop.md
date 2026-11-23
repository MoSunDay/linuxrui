# 2026-11-24 T6.9 D1a：panel 两条 50 ms 轮询事件化——calloop 接管阻塞等待（§9.2 idle）

- Commit: `7e3a878`（代码）+ `1f6dcd5`（基线 clippy 债务清理，非行为改动）；
  基线 `d9dca20`。commit 标题沿用「T6.5」前缀，实为 T6.9 收尾批的
  D1a 处置（evidence 0022 末段「处置仍待 D1 裁决」的落地）
- Scope: `crates/m0-panel/src/{wake,apploop,housekeeping}.rs`（新）、
  `main.rs`、`notifyd.rs`、`notifyd_iface.rs`、`notify_model*.rs`、
  `sni.rs`、`dbusmenu.rs`、`reload.rs`、`crates/config-core/src/watch.rs`、
  `crates/m0-panel/Cargo.toml`

## What & Why

- 根因（evidence 0022 归因）：10 min idle 唤醒 63.51/s 中 ~59/s 来自两条
  50 ms 定时轮询——panel 主循环 TICK 与 notifyd ticker TICK（各 ~20/s）
  及其驱动的 sway roundtrip（19.8/s）；CPU 0.2120% 超预算 2 倍。
- **事件化**：主循环的阻塞等待交给 calloop（只经 sct 的 re-export，
  `features = ["calloop"]`，**零新增 crate**，Cargo.lock 字节不变）。
  事件源三个：Wayland 队列（`WaylandSource<PanelState>`）、worker 唤醒
  socketpair（`wake.rs`：每次发布写 1 字节，水平触发、每次唤醒先
  drain，丢失唤醒只推迟到下一秒时钟重绘不会挂死）、inotify 配置描述符
  （`try_clone_to_owned` 复制，ConfigWatch 仍由循环持有以保留 `&mut`）。
  每次唤醒跑一遍 housekeeping（`housekeeping.rs` = 原 tick 体）；唯一保留
  的周期 deadline 是 1 Hz 时钟重绘（对齐到整秒 +2 ms）。notify-only 模式
  无事件循环，改为带超时阻塞读同一 socketpair。`main.rs` 收缩为模式
  选择 + 装配。
- **notifyd ticker**：睡到 `NotifyModel::next_expiry`（最近倒计时 +1 ms）
  或有工作到来；popup action 与模型变更**共用一条通道**——首版把
  `Changed` 发到无人接收的 `changed_rx`，ticker 永久 `recv()` 阻塞
  （harness S8「busctl 行永不过期」复现）。`Shared::with_model` 在每次
  变更时按距上次 pass 的间隔老化（bus 线程亦然），长时间空闲后到达的
  通知不会被按不存在的时长老化；`NOTIFY_EXPIRED id=` 令牌在 ticker 与
  iface 的 aged_out 两条路径都保留（首版曾丢失，harness 捕获）。
  模型锁在阻塞 recv 前释放（match 临时值曾把锁带过 recv → D-Bus
  「recipient disconnected without replying」）。
- `1f6dcd5`：基线 `d9dca20` 上 clippy `-D warnings` 的 12 处存量命中
  （lifecycle/popup/state/tasklist、bin/m2-toplevel-client、bin/t55-pool-repro、
  sni/dbusmenu 文件内 lint）清零，纯 lint 性质。

## Evidence

- 固定 VM 复测（suite 2）：`docs/evidence/0024-t69-suite2/`、
  `docs/verification/2026-11-24-t65-fixed-vm-measures.md`
- 宿主回归（debug 构建，T6.3 harness 11/11 PASS + 两处回归的复现记录）：
  `verdicts-final.txt` 随附 0024；clippy/test 门禁见
  `docs/verification/2026-11-24-t68-ci.md`
- 代码：`crates/m0-panel/src/apploop.rs`（源注册）、`wake.rs`（socketpair）、
  `notifyd.rs`（ticker/park）

## Notes

- 日志令牌集合与基线逐字一致（harness 断言不放宽）；预算表零放宽。
- 口径：calloop 本身不产生周期唤醒；idle 下残余唤醒 = 1 Hz 时钟 +
  zbus/async-executor 内部定时器 + 外部事件，明细见 0024 attribution。
- 共享宿主 flake（非 panel）：dbus-run-session 起慢、sway xwayland
  初始化 9.7 s 导致 panel 令牌晚于 10 s 预算——复跑即过，无产品改动。
