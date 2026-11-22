# T5.5 验证：apply 闭环（inotify 自重载 + 活体几何 + 故障矩阵 + 诊断页）

日期：2026-11-22 · 代码：本批（T5.5）· 决策：ADR 0011（settings apply =
inotify 自重载，无 daemon、无新总线面）· 证据
`docs/evidence/0020-t55-apply-loop-faults/`

## 结论

四个 crate 离线构建全绿、273 单测全过（config-core 25 / m0-panel 90 /
m0-launcher 102 / m0-settings 56）；`scripts/m3-fault-matrix.sh` 四阶段
**FAULT-MATRIX PASS**（enospc 实跑未触发 skip）；`scripts/
sway-headless-m3.sh all` 五状态 **M3-HARNESS PASS**（含新 live-theme：
像素级证明主题活体切换）。活体几何（高度+锚边）双向像素取证通过，
**无 deferred 回退路径被需要**。途中踩出并修复一个真实 Wayland 协议
bug（shm 池 resize-after-destroy，见 §5）。

## 1. watch 层（config-core::watch，25 测试含新增）

- 纯函数 `coalesce_step`：窗内吞并/窗到即触发/无事件不动 deadline，
  边界（`now == until`）触发——表驱动用例。
- 真实 inotify 集成（tests.rs 追加）：temp+fsync+rename 保存 →
  `poll_change` 在窗内只报一次（合并生效）；重命名覆盖后目录事件
  重臂文件 watch；缺文件不报错；缺父目录 `Err`。

## 2. 面板 apply（m0-panel::reload + state，90 测试）

- `load_config`/`PanelRuntime::new` 复用启动路径；`apply_reload` 纯
  函数产出令牌（theme/hour12 变化、`REDUCED_MOTION` 仅翻转时、
  `unsupported_position`/`CLOCK_TZ_UTC_ONLY` 降级）——6 个 reload
  单测锁令牌集。
- 活体验证（m3 harness live-theme 状态）：dark 文件启动（
  `CONFIG_LOADED` + `REDUCED_MOTION=on` 恰一次）→ `cp` 兄弟文件 +
  `mv` 原子换成 light（与设置保存同形）→ ≤3s 出
  `CONFIG_RELOADED theme=light hour12=0` → 亮条 23802px / 暗 0px /
  强调行 640px（PIL 判定 `verdict=pass`）。
- 活体几何（手工取证 `geo/`，双向）：
  - grow：启动 dark/42/top → `--save-once height=96 position=bottom`
    → `CONFIG_RELOADED` → after 截图 top42_dark=0、bottom96_dark=58380
  - shrink：启动 96/bottom → 42/top → after 截图 bottom96=0、
    top42_dark=23818
  - 两次均无 `CONFIG_RELOAD_ERR`、进程存活。**结论：live 应用成立，
    `CONFIG_RELOAD_DEFERRED` 不需要**（未实现）。

## 3. launcher apply（m0-launcher::reload，102 测试）

- `reload_tokens` 纯函数（theme 令牌 + 动画翻转才补
  `REDUCED_MOTION`）表驱动锁格式；runner tick 第 4 参挂
  `Option<ConfigWatch>`，poll 命中仅换 `SessionState.config`（UI 无
  动画线，运行时换肤出 M3 范围——不放假令牌）。启动打一次
  `REDUCED_MOTION`。

## 4. 设置端（m0-settings，56 测试）

- 诊断页：`diag_rows` 纯函数（家族/tier/路径/schema/保存态）+
  `DIAG_PROTOCOL_CAP=12` 封顶；`d`/`D`/Esc 键路由；`SETTINGS_DIAG
  page=open rows=N` / `page=closed` 令牌；数据取自本连接
  `globals.contents()` → `classify::build_report`（wayland-probe 纯
  函数复用，`Cargo.toml` 增 path 依赖）。
- `--save-once`：`parse_set` 白名单（theme/hour12/height 8..=256/
  position top|bottom/animations）解析期校验；缺文件=新 v2；任何
  load 失败 → `SETTINGS_SAVE_REFUSED kind=<kind>` + 退出码 2（绝不
  覆盖）；保存失败 `SETTINGS_SAVE_ERR kind=io` + 退出码 1。
- 闪烁门控 `flash_active(saved_at, now, animations_on)`：动画关时
  立即熄灭（`FLASH_MS=1500` 只在动画开时流动）。

## 5. 协议 bug：shm 池 resize-after-destroy（本批修复）

- 现象：活体改几何 → 面板整条 disconnect，`WAYLAND_DEBUG` 抓到
  `wl_display.error(wl_shm_pool, 1, "invalid width, height or stride
  (1280x96, 5120)")`；请求序（destroy→resize→create）本身合法。
- 隔离：`bin/t55-pool-repro.rs` 四模式矩阵（`pool-repro/matrix.txt`）
  — 无 surface 三模式全过；**attach+commit 后 destroy→resize 同池
  必挂**；resize→destroy、销毁后换新池、不销毁均过。宿主
  libwayland 1.20 + sway 1.7。
- 修复：`state.rs::apply_pending` 换尺寸时整体 `RawPool::new(2×帧)`
  换池（旧池随旧 buffer 一起销毁；`POOL_RESET_ERR kind=io` 仅近 OOM
  降级令牌）。修复后 §2 双向活体取证通过，90 单测无回归。

## 6. 故障矩阵（scripts/m3-fault-matrix.sh，FAULT-MATRIX PASS）

| 阶段 | 判定行 | 要点 |
| --- | --- | --- |
| concurrent | `writers=8 ok=8 err=0 schema=2 tmp_debris=0` | 8 并发交替 theme，文件始终可解析 v2，零非空 tmp 残留 |
| enospc | `fillers=1 exit=1 bytes=same tmp_debris=0` | 256k tmpfs 填满：`SETTINGS_SAVE_ERR kind=io`、原字节 sha 逐位不变 |
| rename-interrupt | `killed=10 completed=39 raced=11 integrity_failures=0 final=ok` | 预置陈旧 tmp 垃圾；60 连发 ~25% kill（写窗 SIGKILL + 随机 0–40ms 定时各半）；每 5 次严格解析可见文件 |
| future | `exit=2 bytes=same` | v99 → `SETTINGS_SAVE_REFUSED kind=future` + 退出码 2 + sha256 不变 |

- 完整性门控是**严格形态解析器**（宿主 python3.10 无 tomllib）：只
  接受 config-core 生成器输出形态（扁平 key=value/单行数组/节头），
  截断、NUL、半写、异体字节一律拒；另断言 `schema_version==2` 与
  theme ∈ {light,dark,auto}。
- 与计划文案的偏差（已记录于 changelog）：纯定时 kill 在 ~6ms 的
  save-once 上几乎必然扑空（bash 定时器本身 ~6ms 底噪），故对半分
  定时/写窗两种 kill；杀真写者用 `setpriv` 直 exec（runuser fork 会让
  kill 落在壳上）。

## 7. 构建与规模

- `cargo build --offline --release -p m0-panel -p m0-launcher
  -p m0-settings` ✅（含新 bin `t55-pool-repro`）。
- 新文件行数：watch.rs 199 / reload.rs(panel) 199 / reload.rs
  (launcher) 143 / save_once.rs 185 / t55-pool-repro.rs 161 /
  m3-fault-matrix.sh 277 / ADR 0011 69——全部 ≤400。迭代文件最大
  m0-panel/main.rs 675、m0-launcher/runner.rs 660 ≤800。
- `Cargo.lock` 净增 1 行（config-core→libc）；`libc = "=0.2.191"`
  精确锁版，快照已有，零新外部包。
