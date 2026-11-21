# M1 数值 Resource-Limits 表（T3.5 实测固化）

状态：M1 收尾实测记录，依据计划 §9.1/§9.2/§9.3；原始数据见
`docs/evidence/0008-m1-*`（度量脚本 `scripts/m1-measure.sh`，release 构建
`4ae93249a098…`，default feature set）。预算一律不放宽；未测项写明原因。

## 1. 测量口径与环境（含偏离记录）

| 项 | 值 / 口径 |
| --- | --- |
| 主机 | kernel 6.8.0-149-generic，24C Xeon E5-2673 v3 @2.4GHz，32 GiB，sway 1.7 headless（pixman，单输出 1280×800，scale=1） |
| **偏离** | **非 §9.1 固定的 4C/8GiB 专用 VM**，且为多会话共享宿主（测量期间有并行构建负载；冷测多轮观察 P50 噪声 444–713 ms）。结论分级：PASS 项 = 本机证据；FAIL 项 = 本机未达标，**正式冻结以固定 VM 复测为准**（列入 M4 发布硬门槛），不得静默放宽。 |
| fixture | §9.1 口径：300 个有效项 + 边界项（`Hidden=true`、损坏文件、1 MiB+1 超限、9 层深目录）；历史为空。 |
| 启动探针 | 进程创建 → 退出 的代理口径：注入的 `Escape` 在**首个已提交帧**触发（可操作性证明），因此数值 = 启动 + 关闭/回收路径，是"首个可操作帧"的**上界**。无 FIRST_FRAME 日志行，口径如实记录。 |
| wrapper 基线 | runuser+env 链 `/bin/true` P50 = 11.2 ms，单列未扣除（见 `0008-m1-measure-s1-baseline.ms`）。 |
| cold | 每样本前 `sync` + `drop_caches 3`，compositor 保持运行；共享宿主上清的是**整机**页缓存（含 sway/mesa/font 栈），cold 偏保守（偏高）。30 样本（§9.1 口径）。 |
| idle | `/proc/<pid>/status` ctxt_switches 60 s 窗口差值，线性 ×10 外推到 600 s（换算已标注）；本机无 bpftrace/perf，唤醒者归因不可得，TGID 单线程所以计数即全线程。 |

## 2. §9.2 启动预算 vs 实测（warm 30×/cold 30×，P50/P95 ms）

| 预算行 | 预算 | 实测（本机） | 判定 |
| --- | --- | --- | --- |
| launcher warm P50 | ≤150 | **115.4** | PASS（本机） |
| launcher warm P95 | ≤250 | **119.4** | PASS（本机） |
| launcher cold P50 | ≤400 | **444.0** | **FAIL（本机）** |
| launcher cold P95 | ≤700 | **698.6** | **未定（本机）** |

- cold 观察记录（共享宿主噪声幅度 ±25% 级）：**归档 30 样本 444/699**；
  未归档/已作废——557/643（15 样本集，随 30 样本重跑作废）、575/889、
  713/1357（中止运行）、469/544（一次全量重跑，S5 段被宿主并行负载污染
  判无效）。未归档观察 4 组中 2 组 P95 > 700 → 归档 698.6 贴线（余量
  0.2%）**不外推**；共享宿主整机缓存清空 + 代理口径含关闭路径 + 并行
  负载均可解释偏高；**不下结论"达标"，也不放宽预算**：固定 VM 复测为
  M4 发布门槛（计划 §9.1）。
- settings/panel/通知行为 M2 组件，本轮 N/A（无组件可测，非放宽）。

## 3. §9.2 稳定 PSS 与常驻（打开态 owner，settle 3 s 后采样）

| 预算行 | 预算 | 实测 | 判定 |
| --- | --- | --- | --- |
| launcher 稳定 PSS | ≤50 MiB | **11.9 MiB**（smaps_rollup Pss 12,139 kB） | PASS（本机） |
| RSS（单列观测） | — | 17.6 MiB（18,076 kB）；VmHWM == VmRSS（无超稳态峰值） | 观测 |
| 退出后 PSS=0 | 进程退出 | 所有探针退出后 `pgrep` 无 launcher 残留（cold 段每样本前 stale 检查零记录） | PASS（进程口径） |
| 100 次循环净增 ≤5 MiB | — | **未测**：共享宿主系统级 PSS 噪声主导，launcher 为按需进程；随 M2 通知/launcher 循环一并测 | 未测+原因 |
| 无后台索引 | — | Threads=1，task comm 列表仅 `launcher`（`0008-m1-measure-s3-threads.txt`） | PASS |
| idle wakeups（观测项，无预算行） | 报告次数/600s | 60 s 窗口 1324 次 → **外推 ≈13240 次/600s**（线性×10，已标注；方式 ctxt_switches） | 观测 |

## 4. §9.3 M1 行固化

### desktop 文件/扫描缓存（M1，已固化）

| 数值字段 | 固化值 | 证据 |
| --- | --- | --- |
| 单文件字节上限 | **1 MiB**（`MAX_DESKTOP_FILE_BYTES`；实测 1 MiB+1 文件被 reject 并进隔离诊断） | `s5-boundary-stderr.txt` |
| 项数上限 | **5,000**（`MAX_INDEXED_ENTRIES`） | T3.1 常量 + 单测 |
| 扫描缓存项数上限 | **8,192**（`MAX_SCAN_CACHE_ENTRIES`） | 同上 |
| 目录深度上限 | **8 层**（实测 9 层目录整目录隔离，不炸扫描） | `s5-boundary-stderr.txt`（first issue 即深度项） |
| 扫描时间（300 项 + 边界，`--query` 含 rank） | **P50 19.6 ms / P95 25.0 ms**；空目录基线 P50 13.4 ms（Δ≈6 ms 为扫描净开销） | `s5-scan.ms`/`s5-empty.ms` |
| 超限与所有权契约 | 超大 reject、深度整目录隔离、坏项单行诊断不阻断其它项：实测 3 issue 被隔离（stderr 单行），目标行正常应答（同 tier 3 行含目标），`zz` 查询 0 行泄漏，`Hidden=true` 静默掩蔽 | `s5-boundary-*.txt` |

具名常量 + `ScanLimits` 注入（T3.1）即发布配置载体，无第二套数字。

### clipboard（M1 行，处置）

**未实现 → 数值未知，不虚构。** M1 交付物（§8）不含 clipboard 代码路径，
无可测对象；该行移交首个携带 clipboard 组件的里程碑（M2 数值表）按
"单 offer/总缓冲字节/读取时间 + 超限 reject/truncate、仅当前来源可撤销"
契约填定。这是"未测写未知"的记录，不是放宽。

## 5. 依赖闭包（观测项，§9.2 末行）

- 二进制（T3.6 后刷新，2026-11-21）：default 16,276,120 B；
  `--features dbus` 16,752,536 B（+2.93%）。T3.6 复用 0007 已评审的
  zbus 闭包，仅新增调用胶水（+476 KB 中大半为 zbus 链路重排），低于
  10% 审查线，维持 ADR 0007 §9.2 结论：dbus 默认关闭；mock-dbus-app
  2,160,896 B 仅 harness 用（required-features，不入发布件）。
- 动态库（`0008-m1-deps.txt`）：仅 `libxkbcommon`/`libfontconfig`/
  `libgcc_s`/`libm`/`libc` —— 无 GPU/EGL、无 X11 client、无 WebView。
  `cargo tree --locked` 归档同文件。增长超 10% 触发审查的基线即此。

## 6. M0 遗留门槛处置（计划 §4.2，T3.1 changelog 提醒项）

| 遗留 | 处置 |
| --- | --- |
| Orca/AT-SPI 可访问性 | **平台限制记录**：本环境无 Orca/AT-SPI 栈，launcher 未实现 a11y 桥；随首个 a11y 组件（M3/M4）补证。未静默丢弃。 |
| HiDPI / 输出热插拔 | **平台限制记录**：headless pixman 单输出 1280×800 scale=1；scale>1 与热插拔未实现未测，M4 加固期处理。 |
| sway≥1.8 键盘语义 | ADR 0005 的 sway 1.7 限制记录维持（本机仍 1.7）。 |
| headless 无输入 serial | TOKEN_ABSENT（reason=no-input-serial）为 headless 预期路径；focus-grant 仍为观测项（T3.3 证据）。 |

## 7. 结论

- desktop-scan 行：数值已固化并实测（第 4 节），§9.3 该行**填定**。
- 启动/PSS：warm 与 PSS 本机 PASS；cold P50 本机 FAIL、cold P95 贴线
  （余量 0.2%）未定 → 固定 VM 复测列 M4 发布门槛，预算值不变。
- clipboard：未实现 → 未知 + 移交 M2，预算不放宽。
- idle/依赖闭包/退出回落：观测数据归档（第 3/5 节）。
