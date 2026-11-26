# 2026-11-25 T7.0–T7.2/T7.7/T7.8 D1 route A：panel D-Bus 切 tokio 执行器（专用单线程 runtime + enter 守卫）+ 时钟重绘门 + 逐包锁定构建

- Commit: 本文件所在的代码提交；基线 `7ec05fc`（T6.9）；ADR
  `docs/adr/0013-panel-dbus-tokio-runtime.md`（新，Accepted）、ADR 0009 追加
  状态注。evidence `docs/evidence/0025-t70-m4-closeout/`，判读
  `docs/verification/2026-11-25-t70-m4-closeout.md`
- Scope: `crates/m0-panel/Cargo.toml`、`Cargo.lock`（+3 crate）、
  `crates/m0-panel/src/dbus_rt.rs`（新）、`main.rs`、`apploop.rs`、
  `housekeeping.rs`、`notifyd.rs`、`notifyd_iface.rs`、`sni.rs`、`dbusmenu.rs`、
  `src/bin/{m2-notify-client,m2-sni-item,t70-dbus-idle-probe}.rs`（后者新）、
  `scripts/m4/{m4-idle-600,vm-build-vm,vm-build,vm-pull,pkg-build}.sh`、
  `docs/adr/0013-panel-dbus-tokio-runtime.md`（新）、
  `docs/adr/0009-shell-app-lifecycle.md`（状态注）

## What & Why

- **D1 route A（§9.2 idle 唤醒行）**：suite 2 的 5.997/s 残余中 4.0/s 来自
  zbus 5.19.0 在 tokio 之外构建时选的 `async-io` reactor（两条线程各带一个
  定时器辅助的 poll），D1a 事件化碰不到它。候选 b（放宽预算）/c（fork
  `blocking`）均被否；选 a：`m0-panel` 给 zbus 开 `tokio` feature，依赖
  `tokio`（`rt`/`time`/`net`/`sync`，无 `macros`，不另起多线程 runtime）。
  开了 feature 后 zbus 自己的 `block_on` 跑在其**全局多线程 runtime**上，每条
  连接在 build 时即锁定 tokio epoll 后端，`async-io` 的定时 reactor 消失。
- **专用 runtime 线程 + enter 守卫（`dbus_rt.rs`）**：tokio 版 `Executor::spawn`
  无条件走 `tokio::spawn`，从无 runtime 上下文的线程调用即 panic
  「there is no reactor running」（宿主复现：probe 的 `async-io` 模式、harness
  的 m2 helper bin）。因此每进程起一条 `m0-dbus-rt` 线程，驻留一个
  `current_thread` runtime 并 `block_on(pending())` 永久停车；`dbus_rt::enter()`
  返回 `EnterGuard`，**每条触碰 zbus 的线程**都先取守卫：`main.rs`（装配 +
  notifyd 线程）、`sni.rs`（Watcher/Host）、`dbusmenu.rs`、helper bin
  （`#[path = "../dbus_rt.rs"]` 共享同一实现，probe bin 除外——它要对照两种后端）。
- **接口方法改 async（`notifyd_iface.rs`/`sni.rs`）**：`notify`、
  `close_notification`、`register_status_notifier_item` 原来在接口方法内
  `zbus::block_on(emitter.…)`；tokio 后端下改为 `async fn` + `.await`，让信号
  发射跑在 zbus 自己的 runtime 任务里（`MutexGuard` 在 await 前释放，future
  须 `Send`）。
- **时钟重绘门（F3，`apploop.rs`/`housekeeping.rs`）**：重绘条件由「秒变了」
  改为「渲染出的时钟文本变了」（`drawn_second: u64` → `drawn_clock: String`）：
  12h 标签无秒，下一次变化是整分边界（`clock_delay_from` 给 60 s 期限），
  24h 仍 1 Hz（文本确实每秒变）。§9.1 把「无可视变化」定义为 idle 场景、
  时钟变化另测，此门让 12h 配置下的面板真正满足该定义。3 个单测覆盖周期/
  对齐/边界。
- **探针（`t70-dbus-idle-probe`）**：同一 session bus 连接分别在 async-io /
  tokio / tokio-blocking（生产形态）三种后端下持有时长 N 秒，打印 ctxt
  增量。probe 是 panel crate 的 bin，开 feature 后其 `async-io` 模式拿到的
  也是 tokio 后端——从无 runtime 上下文的主线程直接
  `zbus::blocking::Connection::session()` 即触发上述 panic（宿主复现）；
  async-io 的 4.0/s 取自 suite 2 归因（0024）。固定 VM 实测生产形态
  **0.083 次/s / 120 s**（evidence 0025 `probe/`）。
- **逐包锁定构建（`vm-build-vm.sh`）**：cargo 在同一次调用里统一全部
  workspace 成员的 feature，单次 `cargo build --workspace` 会把 tokio 连同
  zbus 的 4 worker runtime 塞给不用它的 settings/launcher（首次 T7 构建实测：
  settings PSS 4,394 → 6,892 kB、4 → 6 线程、二进制 +11.9%；launcher +2.6%）。
  改为 `-p m0-panel`、`-p m0-settings`、`-p m0-launcher` 三次调用。
- **`m4-idle-600.sh` 增 `M4_IDLE_CONFIG=<toml>`**：把配置装进 harness run
  目录并经 `M0_CONFIG` 注入，用于 12h 时钟 idle 场景（`clock.hour12=true`）。
- **构建/打包脚本可追溯（T7.7/T7.8）**：`vm-build.sh` 增 `M4_SRC=worktree`
  （临时 index 快照未提交工作树，真实 index 不动）与 `M4_VENDOR_TGZ=<tarball>`，
  日志首行记 `SRC_TREE=<tree sha>`；`vm-pull.sh` 把 `ldd-all.txt` 纳入
  `SHA256SUMS.vm`（no-X11 门禁读它，不再「按信任拷贝」）；`pkg-build.sh`
  每次运行落 `logs/pkg-build.log` 转录（`PKG_BUILD_LOG` 可覆盖）。

## Evidence

- 固定 VM（m4-vm-deb12）逐包锁定构建 + suite 4 + 两种时钟场景的 600 s
  idle（perf `sched:sched_waking` TGID 归因）：`docs/evidence/0025-t70-m4-closeout/`
- D-Bus 侧成本：tokio worker 4 次唤醒 / 600 s（suite 2 为两条 `blocking`
  线程 2,400 次）；线程拓扑 12 = panel 4 + `m0-dbus-rt` + 4 `tokio-rt-worker`
  + 惰性 blocking 池
- 宿主回归：T6.3 harness 11 组 EXIT=0（`host-harness/verdicts-final.txt`）
- 门禁：fmt 0 / clippy 0 / test 378/0 / audit 0 / deny ok / tree / ldd 无 X11
  （`gates/summary.txt`）

## Notes

- `Cargo.lock` 恰好 +3 crate（mio 1.2.4、socket2 0.6.5、wasi 0.11.1），540 → 543，
  零移除；`cargo tree -p m0-settings`/`-p m0-launcher` 无 tokio。
- panel 二进制 3,839,000 → 4,302,776 B（+12.1%，超过 §9.2 依赖闭包「增长
  超 10% 审查」观测线）：即 tokio runtime 本体，已在 ADR 0013 记录并审查；
  三产物合计 +1.7%。动态库闭包不变（ldd 仅 libgcc_s/libc）。
- 预算表零放宽；默认 24h 带秒时钟的 1 Hz 重绘属「周期 UI」，按 §9.2
  与 idle 行分开报告（判读见 t70 核验文档 §4）。
