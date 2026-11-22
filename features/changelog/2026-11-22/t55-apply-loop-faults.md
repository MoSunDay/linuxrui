# 2026-11-22 T5.5 apply 闭环：inotify 自重载（无 daemon/无新总线面）+ 活体改几何 + 故障矩阵

- Commit: 本批
- Scope: `crates/config-core/src/watch.rs`（新，199 行）+
  `Cargo.toml`（`libc = "=0.2.191"`）、`crates/m0-panel/src/reload.rs`
  （新，199 行）+ `reload_tests.rs` + `state.rs`（池重建修复）+
  `bin/t55-pool-repro.rs`（调试复现 bin）、
  `crates/m0-launcher/src/reload.rs`（新，143 行）+ `runner.rs`（tick
  挂 watch）、`crates/m0-settings/src/save_once.rs`（新，185 行）+
  `model.rs`/`view.rs`/`input.rs`/`messages.rs`/`apply.rs`/`main.rs`
  （诊断页 + save-once CLI + 闪烁门控）、
  `docs/adr/0011-settings-apply-inotify-self-reload.md`（新）、
  `scripts/m3-fault-matrix.sh`（新 harness）、
  `scripts/sway-headless-m3.sh`（+live-theme 状态）、
  `docs/evidence/0020-t55-apply-loop-faults/`、
  `docs/verification/2026-11-22-t55-apply-loop-faults.md`

## What & Why

- **apply 机制 = inotify 自重载**（ADR 0011）：拒绝 settings daemon、
  拒绝新 DBus Properties 面、拒绝 SIGHUP。`config-core::watch` 每个
  常驻组件一个 `Watcher`（file `IN_CLOSE_WRITE|IN_DELETE_SELF|
  IN_MOVE_SELF` + 父目录 `IN_MOVED_TO|IN_CREATE` 按名过滤——原子
  保存换 inode，目录事件是主信号并重臂文件 watch），非阻塞 fd、
  事件循环 tick 里轮询，**120ms 纯函数合并窗**
  （`coalesce_step`）把并发风暴压成一次重载。缺文件不算错（目录
  watch 能看到首次保存），缺父目录才是 `Err`。`libc` 精确锁版（快照
  已有，`Cargo.lock` 仅 +1 行）。
- **面板活体应用**（`m0-panel/src/reload.rs`）：重载复用启动同一条
  `config-core::load`；失败保当前运行时并打 `CONFIG_RELOAD_ERR
  kind=<与 CONFIG_FALLBACK 同集>`，绝不带坏配置崩溃。主题/时钟
  即时生效（`CONFIG_RELOADED theme=<t> hour12=<0|1>`）；**几何
  （高度/锚边）活体生效**——`apply_geometry` 走 layer
  set_anchor/set_exclusive_zone/set_size+commit，configure→
  `apply_pending` 换缓冲。`REDUCED_MOTION=on|off` 只在动画开关翻转
  或启动时打（on=动画关）。
- **活体几何踩出并修掉一个真协议 bug**：`apply_pending` 原来对同池
  `resize`，而 libwayland 1.20 在"销毁已提交 buffer 后再 resize 同一
  池"时服务端池账目错乱，create_buffer 报
  `invalid width, height or stride` → 面板整条 disconnect（此前无头
  harness 从不变更输出尺寸，该路径从未被踩过）。修复 = 换尺寸时
  **整体换新池**（RawPool::new 恰好 2×帧字节）；排序矩阵与最小复现
  见 `bin/t55-pool-repro.rs` + 证据
  `pool-repro/matrix.txt`（destroy→resize 挂；resize→destroy / 换新池
  / 不销毁 三者过）。
- **launcher 最小诚实应用**：`SessionState.config` 原位替换 +
  `CONFIG_RELOADED theme=<t>`；slint UI 无动画/过渡（grep 锁），主题
  运行时换肤出 M3 范围，不放假"已应用"令牌。启动打一次
  `REDUCED_MOTION`。
- **m0-settings 诊断页**（复用 wayland-probe 纯函数）：`d` 键进
  `SETTINGS_DIAG page=open rows=<n>`，列出 compositor 家族、协议
  tier（ok/degraded/missing，取自 `classify::build_report` +
  `globals.contents()` 实测）、配置路径/schema 版本/保存态；
  `page=closed` 返回。Esc 仍退出。保存成功闪烁 `FLASH_MS=1500`
  受动画开关门控（`flash_active` 纯函数）。
- **`--save-once` CLI**（无 Wayland/dbus/窗口）：`--config PATH` +
  `--set key=value`（解析期校验），stdout 打
  `SETTINGS_SAVE_OK path=`/`SETTINGS_SAVE_ERR kind=`/
  `SETTINGS_SAVE_REFUSED kind=future`，退出码 0/1/2；缺文件=全新
  v2 默认，**任何读不懂（future/parse/io）一律 REFUSED 绝不覆盖**。
- **故障矩阵**（`scripts/m3-fault-matrix.sh`，无 sway 也能跑）：
  `concurrent`（8 并发交替 theme 保存→文件始终是可解析 v2、零 tmp
  残留）、`enospc`（256k tmpfs 填满→`SETTINGS_SAVE_ERR kind=io` +
  原字节逐位不变；挂载不可用时 skip reason=no-mount-privilege）、
  `rename-interrupt`（预置陈旧 tmp 垃圾 + 60 连发保存、~25% 写窗内
  SIGKILL→每 5 次校验可见文件完好）、`future`（v99→REFUSED+退出码
  2+sha256 不变）。tomllib 门控因宿主仅 python3.10 改为**只接受
  生成器形态的严格解析器**（截断/NUL/异体字节一律拒）。

## Evidence

- `docs/evidence/0020-t55-apply-loop-faults/`：
  - `faults/`（FAULT-MATRIX PASS，四阶段 verdict 行 + 各阶段日志）
    + `faults-run.txt`
  - `m3/`（M3-HARNESS PASS：light/corrupt/future/clock12/**live-theme**
    五状态；live-theme 为 dark 启动→cp+mv 原子换 light→3 秒内
    `CONFIG_RELOADED theme=light`→亮条像素 23802/暗 0，
    REDUCED_MOTION 恰一次）+ `m3-run.txt`
  - `geo/`（活体几何双向取证：grow 42→96/bottom 与 shrink 96→42/top
    前后截图 + 暗像素带计数，如 after bottom96_dark=58380、top42=0）
  - `pool-repro/`（ordering matrix + attach 模式 WAYLAND_DEBUG 失败
    痕）
  - `unit-tests/`（config-core 25 / m0-panel 90 / m0-launcher 102 /
    m0-settings 56）
- `docs/verification/2026-11-22-t55-apply-loop-faults.md`：单测/构建/
  harness 判定明细与偏差记录

## Notes

- **live-vs-deferred 决策：全 live，无 `CONFIG_RELOAD_DEFERRED`**。
  几何活体改被像素取证双向证实；该令牌未实现也未需要。
- rename-interrupt 的 kill 机制与计划文案有偏差并如实记录：本机
  save-once 全程仅 ~6ms，bash 最便宜定时器就要 ~6ms，纯"随机
  0–40ms 后 kill"几乎必然扑空；故 kill 迭代对半分——**定时 kill**
  （规格字面，扑空记 raced）与**写窗 kill**（无 fork 自旋盯本写者
  pid 命名的 temp 文件出现即 SIGKILL，恰好落在 write_all→fsync→
  rename 的崩溃点上）。杀真写者用 `setpriv` 直 exec（runuser 会
  fork，杀壳孤儿化真进程）。
- `m3-fault-matrix.sh` 的 enospc 阶段在本机实测 fillers=1（首个
  256k dd 恰好放下即满盘），属预期路径非凑数。
- `t55-pool-repro.rs` 保留为常驻调试 bin（state.rs 修复注释引用它为
  复现入口），与 m2-* harness bin 同类。
- launcher `SessionState.config` 换引用后 slint 侧主题不变色——
  UI 无动画线已在 T5.3/5.4 grep 锁定，运行时换肤留 M4。
