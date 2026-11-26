# T6.5 固定 VM 量化（§9.2 全行）：suite 1 idle FAIL×2 → D1a 事件化 → suite 2 复测

日期：2026-11-24 · 代码 `1f6dcd5`（D1a `7e3a878`）· 计划 §9.1/§9.2、§12 第 8 项
· 证据 `docs/evidence/0022-t65-fixed-vm-measures/`（suite 1/1b）、
`docs/evidence/0024-t69-suite2/`（suite 2）

## 结论

**PASS（§9.2 除 idle 唤醒外全行）+ 1 项 FAIL 待裁决**：D1a 之后固定 VM
suite 2 全部 13 个 stage rc=0（原文误计 14，以 stages.txt 13 行为准）；启动/PSS/循环/逐页行全 PASS 且与 suite 1
同量级；10 min idle **CPU 0.2120%→0.0833%（PASS，预算 ≤0.1%）**，唤醒
**63.51/s→5.997/s（仍 FAIL，预算 ≤2/s）**——残余 6.0/s 中 4.0/s 为
zbus→`blocking` 线程池的依赖内部空闲定时器，2.0/s 为 1 Hz 时钟重绘，
本批约束内不可修，交 D1 裁决（T6.9 文档 §3）。预算零放宽。

## 1. 两轮对照（固定 VM m4-vm-deb12，30 样本，P50/P95 ms）

| 行 | suite 1（`d9dca20`） | suite 2（`1f6dcd5`） | 预算 | 判定 |
| --- | --- | --- | --- | --- |
| launcher warm / cold | 80.7/91.4 · 187.7/210.7 | 81.2/86.3 · 190.6/219.0 | ≤150/250 · ≤400/700 | PASS |
| panel warm / cold | 27.7/34.4 · 67.1/72.0 | 32.8/34.4 · 75.7/79.8 | ≤250/400 · ≤600/900 | PASS |
| 通知 warm / cold | 72.7/76.5 · 109.9/116.7 | 25.3/27.6 · 67.6/70.3 | cold ≤600/900 | PASS |
| panel 常驻 PSS（SNI 洪泛） | 4870→4887 kB | 4981→4973 kB | ≤60 MiB | PASS |
| settings warm / cold | 33.4/39.5 · 79.1/89.3 | 32.6/33.6 · 82.0/90.2 | ≤200/350 · ≤500/800 | PASS |
| settings PSS / 逐页 | 4390 · 4380–5702 kB | 4394 · 4391–5609 kB | ≤70 MiB | PASS |
| 100 次循环净增 PSS | 0 KiB / 91 s | 0 KiB / 92 s | ≤5120 | PASS |
| 10 min idle CPU | 0.2120%（0022 口径；同口径 0.530%，勘误见 0024） | **0.0833%** | ≤0.1% | **FAIL → PASS** |
| 10 min idle 唤醒 | 63.51/s | **5.997/s** | ≤2/s | **FAIL → FAIL**（残余见 §2） |

读数注记：通知 warm/cold 由 72.7/109.9 降至 25.3/67.6 ms（各降约
45 ms），机制未单独验证、仅作记录；panel 启动 +5/+8 ms 在 runuser 包装
基线（~18 ms）噪声范围内，不构成回归（预算裕量 >7×）。

## 2. idle 归因（perf sched:sched_waking，TGID 全线程，600 s 原始计数）

| 来源 | suite 1 | suite 2 | 性质 |
| --- | --- | --- | --- |
| panel 主循环 50 ms TICK | 20/s | 0 | 本项目 → 已事件化 |
| notifyd ticker 50 ms TICK | 19.93/s | 0 | 本项目 → 已事件化 |
| sway 回包（由轮询驱动） | 19.80/s | 1.002/s（仅时钟重绘回包） | 随上两项消失 |
| `blocking` 线程池空闲定时（zbus 依赖） | 3.996/s | 3.996/s（blocking-1/2 各 1.998/s） | 依赖内部，未变 |
| 1 Hz 时钟重绘定时 | ≤1/s（含于 TICK） | 1.0/s | 周期 UI |
| 外部事件（dbus/sshd 等） | 0.07/s | 0.008/s | 外部 |

D1a 消除的是前两项及其派生的 sway 往返（~59.7/s → 2.0/s）；CPU 由
318 jiffies 降至 50（主线程 42 = 1200 次唤醒 × 0.35 ms）。

## 3. 残余 FAIL 的性质与可选处置（需 D1 裁决，本批不越界）

- `blocking-1/2` 是 zbus 5.19.0 为 unix socket 一次性阻塞任务
  （`peer_credentials`/`close`）经 `blocking` 1.7.0 池派生的线程；该池空闲
  线程 `wait_timeout(500 ms)` 且 `thread_count ≤ thread_limit` 时永不退出
  → 每线程恒 2 Hz，与本项目事件化无关。`BLOCKING_MAX_THREADS=1` 不可行
  （线程仍不退出，且两个并发阻塞任务共用一个线程会饿死）。
- 候选 a：zbus 切 tokio 执行器（`features=["tokio"]`）——Cargo.lock 新增
  crate，运行时语义变化，需重新跑全部门禁与本套件；候选 b：接受并重定
  唤醒基线（预算改动，需明示）；候选 c：fork/patch `blocking`（改源，
  违反锁定供应链口径）。本批约束（零新增 crate、预算不放宽）下三者均
  不执行。

## §12 勾稽

第 8 项「固定 fixture/cold runner 执行启动、PSS、600s wakeups、回落与
依赖观测，公开原始结果」——执行与公开完成（0022/0024 原始数据随附），
idle 唤醒行结果为 FAIL 并如实公开，不构成该项的"通过"声明。
