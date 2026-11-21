# T3.6 — 应用侧 D-Bus activation（M1 P1-a 关闭）

- 日期: 2026-11-21
- 决策依据: ADR 0008（`docs/adr/0008-application-dbus-activation.md`）；
  T3.5 收口评审 P1-a 决断 (a)「补实现」。
- 范围: `launch-core` DbusActivation 纯计划 + bus name 推导/校验；
  `m0-launcher` index/spawn/runner 接线 + `dbus_activation.rs`（纯决策
  层常编译，zbus 胶水 feature 门控）+ `mock-dbus-app`；harness I 段；
  t35 §8 行 2 回填；§5 双 feature 尺寸刷新。

## What was verified, and how

- **单测（离线）**：launch-core 30 绿（24 旧 + 6 新：token 有/无 →
  platform-data 写/省、bus name 推导与可见失败、exec-less activatable
  可计划、action av=files、非 activatable 保持进程计划）；m0-launcher
  default 100 绿 / dbus 99 绿（含 dbus_activation 纯决策 7 测：预算常
  量、日志行不含值、Pending/超时/worker 沉默/完成五态、feature-off
  Skipped）。
- **harness（活体，sway headless + dbus-run-session）**：A–H 全量回归
  无回归（pixel audit 13/13 True）；I 段四分支：
  - I1 无 token：`DBUS_ACTIVATE_REQUESTED … startup-id=absent` +
    `DBUS_ACTIVATE_OK` + mock 记录 `Activate startup-id=absent`（键省略）
  - I2 转发 token（singleton Show 转发 `fwd-i2-harness-token` len=20）：
    `TOKEN_FORWARD_RECEIVED len=20` + `SINGLETON_SHOW_DEDUP` +
    `TOKEN_INJECTED source=forwarded` + REQUESTED `startup-id=len:20` +
    OK + mock `Activate startup-id=len:20`（两侧长度一致）
  - I3 `--hang` mock：mock 恰好记录 **1 行**（单次调用，超时后无重试）+
    `DBUS_ACTIVATE_FAILED bus=org.m0.MockApp reason=timeout` + exit 1
  - I4 default 二进制（feature off）：`DBUS_ACTIVATE_SKIPPED
    bus=org.m0.MockApp reason=feature-disabled` + exit 1（不 Exec 回退）
- **质量门**：`cargo fmt --all -- --check`、双 feature
  `cargo clippy … -D warnings` 全净；`cargo test --workspace --locked`
  219 绿 + `--features m0-launcher/dbus` 218 绿（差 1 为 feature-off
  独有的 dbus_name 降级测，cfg 预期）。

## Commands

- 终跑（exit 0）：`bash scripts/sway-headless-launcher.sh
  /tmp/m0-launcher-default /tmp/m1-t36-harness /tmp/m0-launcher-dbus`
- 复现构建：`cargo build --release --locked` →
  /tmp/m0-launcher-default（16,276,120 B）；
  `cargo build --release --locked --features m0-launcher/dbus` →
  /tmp/m0-launcher-dbus（16,752,536 B）+ mock-dbus-app（2,160,896 B，
  与 dbus 二进制同目录，harness 按兄弟路径取用）。

## Observation items (carried, not new)

- zbus 依赖闭包：+2.93%（<10% 审查线，§5 已刷新），维持 ADR 0007 结论。
- cold 启动预算（P1-b）：本批未触碰预算路径（dbus 调用仅 feature-on
  且运行时路径），固定 VM 复测仍挂 M4 门槛不变。
- `Open`（文件面）与 feature 默认翻转：显式 Non-goal（ADR 0008 #3/#5）。

## Review (six sections, batch gate)

1. **Scope**: §6.1「D-Bus 启动」契约逐条落齐（Activate/
   ActivateAction、av=files 无则空、platform-data 有 token 才写、
   值不落日志、失败可见、不 Exec 回退、超时禁重试）；t35 P1-a 以实现
   关闭并回填 §8 行 2；无 T3.7+ 提前量。
2. **Design**: 纯计划层（launch-core 数据类型 + bus name 推导，zbus
   校验规则镜像）与运行时（worker 单次调用 + parked 轮询 + 5 s 预算 +
   迟到应答丢弃）分离；复用 ADR 0006/0007 的 token 单次消费（vault）
   与 0007 #5 值不落日志纪律；feature 门控延续 0007 #3。
3. **Implementation**: 决策层全部无守护进程可测；`#[interface]` mock
   豁免按 ADR 0008 #7 记录（绑定边界胶水，无域状态）；行数：dbus_
   activation.rs 302、mock-dbus-app.rs 126、harness 737（<800 迭代
   上限；新增 ~135 行）；日志 token 与既有模块风格一致
   （DBUS_ACTIVATE_*）。
4. **Tests & evidence**: 7 新 launch-core 测 + 7 决策层测 + 1 index
   过滤测；首轮 harness 两处红均为真实缺陷当轮修（mock 长度经 Display
   计入引号 → 按 variant 取长度；H2 NameHasOwner 单点采样竞速 → 轮询
   探测）+ 一处宿主时序抖动（A 首帧）重跑排除；修复后**全量重跑**归档
   （11 份 0009-t36-launcher-* 证据），无单点重跑。
5. **Docs**: ADR 0008（112 行）、本记录、changelog、t35 回填、§5 刷新；
   harness 头注释补 I 段说明。
6. **Risks & leftovers**: 超时后 worker 线程随进程退出被收割（不做
   join——join 会把 25 s zbus 内部超时带进退出路径）；mock `--hang` 阻
   塞的是执行器线程（同进程无其他调用，可接受）；M2 需复审 feature
   翻转前后的 zbus 启动成本对 warm 预算的影响。

Verdict: PASS — 无 P0/P1；P2 为上述记录在案的 leftovers。M1 §8 退出
条件自此 11/11 全 PASS（P1-b 预算口径按 T3.5 决断携带至 M4 固定 VM
复测）。
