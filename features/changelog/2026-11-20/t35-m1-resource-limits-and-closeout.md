# 2026-11-20 T3.5 M1 数值 resource-limits 表与收口评审（M1 Batch 5 / 收口）

- Commit: 待提交（T3.4 已打标 `v0.7.0-t34`，本批其上；M1 tag 由人工定）
- 本地代码根: /data2/linuxrui
- Scope: `scripts/m1-measure.sh`（S1–S6：warm/cold 启动、常驻 PSS、
  idle wakeups、扫描时延与隔离、活体 locale）；`docs/
  m1-resource-limits.md`（§9.2 预算对账 + §9.3 desktop-scan 行固化 +
  clipboard N/A 落字 + §4.2 M0 遗留处置）；harness A–H 全量回归 +
  `cargo test --workspace` 189 绿；§8 M1 退出条件逐项评审
  （`docs/verification/2026-11-20-t35-m1-closeout.md`）。

## What & Why

- M1 的收口不是"宣布完成"而是"数值落表 + 逐项对账"：§9.2 说 M1 起
  启动/PSS/idle 冻结为发布硬预算，那么收口就必须拿出实测数字和
  未达标项的诚实分级，否则预算形同虚设。
- 实测（共享宿主，非 §9.1 固定 VM，已分级）：warm P50/P95 =
  115.4/119.4 ms（预算 150/250，PASS）；cold P50/P95 = 444.0/698.6 ms
  （预算 400/700，**P50 FAIL 本机、P95 贴线（余量 0.2%）判未定**→固定
  VM 复测为决断口径）；PSS 11.9 MiB（预算 50，PASS）；Threads=1（无
  后台索引断言 PASS）；扫描 300 项 P50 19.6 ms，3 坏项隔离零泄漏；
  zh_CN 活体 locale PASS。
- §9.3 desktop-scan 行**固化**：1 MiB / 5,000 项 / 8,192 缓存 / 深度 8
  （T3.1 具名常量即发布配置，无第二套数字）；clipboard 行 N/A 落字
  （M1 无组件，移交 M2，"未测写未知"而非放宽）。
- **评审发现（P1，需人工）**：(a) §6.1 的 D-Bus 启动契约
  （`DBusActivatable=true`→`org.freedesktop.Application`）T3.1–T3.4
  未实现且缓期链条断裂（t33 说→T3.4，t34 实做的是 launcher 自身
  bus name）；(b) cold P50 超预算的决断口径（固定 VM 复测 vs 中间
  tag vs 优化）。两者都不自行处置——**tag 决策与 GAP 处置交人工**。
- 度量探针两处缺陷当轮发现当轮修（sleep120 超 keys.rs 60 s 上限；
  query 匹配显示名而非 id——首轮 `app0042`/`probe` 探空），修后
  **全量重跑**归档，无单点证据。
- 收口评审问五 1–3 修正当轮落盘：cold 样本 15→30（§9.1"各至少 30"为
  硬口径，披露≠授权）、度量脚本加 root-only guard（删非 root 死路
  分支）、cold P95 判定 PASS→未定（贴线不外推）；修后**全量重跑**归档
  30 样本新基线，旧 15 样本集作废删除（噪声观察记录保留；一次重跑 S5
  段被宿主并行负载污染判无效未归档）。

## Evidence

- `docs/evidence/0008-m1-measure-*`（23 文件：S1–S6 原始数据+summary）
- `docs/evidence/0008-m1-regress-summary.txt`/`-sway.log`（A–H PASS 0）
- `docs/evidence/0008-m1-deps.txt`（ldd + binary 尺寸 + cargo tree）
- 复现：`scripts/m1-measure.sh <binary> <outdir>`；
  `scripts/sway-headless-launcher.sh <default> <outdir> <dbus>`
- 评审：`docs/verification/2026-11-20-t35-m1-closeout.md`（六节评审
  PASS-with-conditions，P1×2 列明）；数值表：`docs/m1-resource-limits.md`

## Non-goals（划走）

- cold 预算决断与 §6.1 D-Bus 启动 GAP 处置：人工（上）；本批不自行
  放宽预算、不自行改计划。
- 固定 VM（§9.1 4C/8GiB）复测：环境不可得，列为 M4 发布门槛。
- clipboard 数值、100 次循环净增、bpftrace 唤醒归因：M2（表内已落字
  理由）。
- zbus feature 构建的启动开销对预算的影响：M2 预算评审测。
- tag `v0.8.0-m1-close` / `v1.0.0-m1`：人工定（含 P1-a/b 处置选项）。
