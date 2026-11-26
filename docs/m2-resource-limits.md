# M2 数值 Resource-Limits 表（T4.6 实测固化）

状态：M2 收尾实测记录，依据计划 §9.1/§9.2/§9.3；原始数据见
`docs/evidence/0015-t46-m2-closeout/`（测量脚本 `scripts/m2-measure.sh`，
release 构建 `3309afa`/`v0.9.4-t45`）。M1 表（`docs/m1-resource-limits.md`）
中标记 "M2 组件本轮 N/A" 的行在此补齐；预算一律不放宽，未测项写明原因。

## 1. 测量口径与环境（含偏离记录）

| 项 | 值 / 口径 |
| --- | --- |
| 主机 | kernel 6.8.0-149-generic，24C Xeon E5-2673 v3 @2.4GHz，32 GiB，sway 1.7 headless（pixman，单输出 1280×800，scale=1），m0run 隔离用户 |
| **偏离** | **非 §9.1 固定的 4C/8GiB 专用 VM**，多会话共享宿主（M1 同款偏离；cold 段整机缓存清空叠加并行负载，见 §2 离群注记）。结论分级沿用 M1：PASS=本机证据；FAIL=本机未达标，正式冻结以固定 VM 复测为准（M4 发布硬门槛），不得静默放宽。 |
| 被测二进制 | release `m0-panel` 3,363,936 B（T4.6 重测，含 zbus 链接），与 M1 的 shipped-probe 口径一致 |
| panel 启动就绪 | 首个服务绑定日志行（`TASKLIST_OK` \| `SNI_WATCHER_OK`，2ms 轮询）——**无首帧日志**，该口径是"首个可操作帧"的**下界**代理（M1 launcher 用注入 Escape 上界代理，口径差异如实记录） |
| 通知激活就绪 | `NOTIFYD_OK` 日志行（名字取得）+ 窗口外一次 `GetCapabilities` 服务断言（root 不能直连 m0run 的 abstract bus，断言经 runuser，不计入窗口） |
| cold | 每样本前 `sync` 隐含 + `echo 3 > drop_caches`（样本窗外），compositor/bus 保活；共享宿主上清的是**整机**页缓存（M1 同款保守口径）。30 样本 |
| PSS | `/proc/<pid>/smaps_rollup` Pss；场景=panel(tasklist+tray+notify) + 1 个 SNI item + 8 条 never-expire 通知（双 sender 各 4） |
| idle | `/proc/<pid>/status` ctxt_switches 60s 窗口差值 ×10 线性外推（换算已标注）；本机无 bpftrace/perf，唤醒者归因不可得；面板 1Hz 时钟重绘计入窗口 |

## 2. §9.2 M2 预算行 vs 实测（warm/cold 各 30×）

| 预算行 | 预算 (ms) | 实测（本机） | 判定 |
| --- | --- | --- | --- |
| panel 会话启动 warm P50/P95 | ≤250 / ≤400 | **20.2 / 24.4**（runuser 包装基线 P50 13.3ms 未扣除） | PASS（本机） |
| panel 会话启动 cold P50/P95 | ≤600 / ≤900 | **110.4 / 128.5** | PASS（本机） |
| 通知 D-Bus 冷激活 cold P50/P95（单独报告，不与 panel 启动合并） | ≤600 / ≤900 | 本机 **164.5 / 5430.7**；固定 VM 复测 **109.9 / 116.7** | 本机 P50 PASS、P95 FAIL；**固定 VM 复测双 PASS（发布门槛关闭）** |
| （同上，warm 观测） | — | 70.1 / 73.1 | 观测 |

- 通知 cold 离群注记：28/30 样本 ≤455ms，两个离群 5431/6093ms —— 整机
  drop_caches 后共享宿主并行负载的 I/O 争用（与 M1 launcher cold 的
  偏离同类：444–713ms 且多组观察跨线）。**不下结论"达标"，不放宽预算**：
  固定 VM 复测为 M4 发布门槛。→ 复测已完成（2026-11-22，M4 固定 deb12 VM，
  evidence 0022 附页）：P50/P95 = 109.9/116.7 ms 双 PASS，本行发布门槛关闭。

## 3. §9.2 稳定 PSS 与常驻（panel 模式 + SNI + 通知）

| 预算行 | 预算 | 实测 | 判定 |
| --- | --- | --- | --- |
| shell-app panel 模式（含通知/SNI）稳定 PSS | ≤60 MiB | **4.18 MiB**（Pss 4,282 kB，settle 3s，8 通知 + 1 tray item 常驻） | PASS（本机） |
| 100 次通知循环后常驻净增 | ≤5 MiB | **+19 kB**（4,282 → 4,301 kB；100-Notify 洪泛后 settle 3s；added=12 rate_drop=96 evicted=4 见注） | PASS（本机） |
| 线程清单（核心常驻=仅 panel） | — | 10 线程：主组 4 + `blocking-1/2`（zbus blocking executor）+ `async-io` + 3× zbus 连接读循环 | 观测 |
| idle wakeups | 报告次数/600s | 60s 窗口 2,390 次 ctxt_switches ≈ 39.8/s → **23,900/600s**（线性×10 已标注） | 观测（ ctxt_switches 代理，非唤醒计数；无 bpftrace） |

- 100 次洪泛语义注记：第三 sender 发 100 条 → 4 条入库（触发 4 条 LRU
  逐出，`NOTIFY_EVICTED`=4）、96 条 per-sender 限流丢弃
  （`NOTIFY_RATE_DROP`=96）——与 §9.3 行为契约一致，净增仅 +19 kB。
- idle 39.8 次/s 上下文切换**不可**直接对照 "≤2 次唤醒/s" 预算行：
  ctxt_switches 计入 1Hz 时钟重绘的 wayland frame 往返与 zbus 读循环
  park/unpark（一次唤醒可产生多次切换）。§9.1 规定的 bpftrace/perf
  TGID 归因在本机不可得，唤醒口径留 M4 固定 VM（M1 表同款注记）。
  固定 VM 实测（M4 T6.9，perf `sched:sched_waking` 600 s）：63.51/s
  （suite 1）→ 5.997/s（D1a 事件化后 suite 2），预算 ≤2/s 仍 FAIL——残余
  4.0/s 为 zbus→`blocking` 线程池空闲定时、2.0/s 为 1 Hz 时钟重绘，待
  D1 裁决，见 `docs/verification/2026-11-24-t65-fixed-vm-measures.md`。
- 状态注（2026-11-25/26，D1 route A / ADR 0013）：panel 的 zbus 切 tokio 执行器
  后，固定 VM suite 4 中 D-Bus 侧唤醒 4.0/s → **5 次/600 s（0.008/s）**，且全部
  是起窗约 9 s 时 3 条惰性 blocking 池线程 keepalive 到期退出的一簇；§9.1
  「无可视变化」场景（12h 时钟标签，2026-11-26 复测）**24 次/600 s = 0.040/s
  （主线程 20 = 每个整分边界一对定时 + sway 回包；D-Bus 侧 4；外部 0）、
  CPU 0.0000% → PASS**。默认 24h 带秒时钟下主线程仍 1 Hz 重绘（周期 UI
  2.0/s），按 §9.2 与 idle 行分开报告，不改预算。线程拓扑变为 12 = panel 4 +
  `m0-dbus-rt` + 7 `tokio-rt-worker`（zbus 全局 runtime 4 worker + 3 条惰性
  blocking 池线程，后者 keepalive 到期即退出，idle 窗末 9 线程），上表「线程
  清单」行是 T4.6 时点的观测记录。见
  `docs/verification/2026-11-25-t70-m4-closeout.md` §4。
- 退出与回落：notify-only/名字冲突的进程级退出由 0015 harness S10/S11
  覆盖（`exit=grace-elapsed`/`exit-revoked` 后进程消失、panel A 不受
  影响）；系统级 PSS 回基线因共享宿主噪声（M1 §3 同因）不在本机判读。

## 4. §9.3 M2 行固化

### 通知文本/action/速率/队列（M2，已固化）

具名常量即发布配置载体（`crates/m0-panel/src/notify_model.rs`），无第二套数字。

| 数值字段 | 固化值 | 证据 |
| --- | --- | --- |
| 摘要/正文字节上限（超限 truncate，字符边界） | summary **160** / body **640**（`MAX_SUMMARY/BODY_BYTES`） | 单测 `oversized_text_is_truncated_on_char_boundaries`；harness S7（200T/700Y 载荷 → `NOTIFY_TRUNCATED id=5`） |
| action 数上限 | **3 对**（`MAX_ACTIONS`，超限丢弃并诊断） | 单测 `action_pairs_are_bounded_and_validated`；S7 5 对 → `NOTIFY_ACTIONS_DROPPED kept=3` |
| action key/label 字节上限 | key **64** / label **96**（超限 drop 该对） | 同上单测（空 key/超长 key 拒收） |
| 每 sender 速率 | **活跃并发 4**（`MAX_PER_SENDER`；非时间窗：第 5 条起 drop 并诊断，replace 不受限） | 单测 `per_sender_flood_cap_drops_without_storing`；S8 6 连发 → 2×`NOTIFY_RATE_DROP`；0015 s5 100 发 → 96 drop |
| 全局队列 | **8 条**（`MAX_ACTIVE`，超限 LRU 逐出 + reason=4 信号） | 单测 `global_cap_evicts_oldest_with_reason_four`；S8 10 busctl sender → 6×`NOTIFY_EVICTED` |
| expire 语义 | `-1`→默认 **5s**；client 值 clamp 至 **60s**；`0`=never | 单测 `expire_zero_never_expires_but_caps_do`；S9 `-1` → 5s 归空 |
| desktop-entry hint | 保留并约束长度（激活路径入口） | 单测 `desktop_entry_hint_is_bounded_and_kept`；S1→`NOTIFY_APP_ACTIVATED` + marker |
| sender 所有权 | 只能 replace/close/触发**自己**的通知：foreign close 拒绝（`NOTIFY_CLOSE_REJECTED`）、foreign replace 保留旧行并铸新 id、崩溃后行存续 | 单测 `owner_replaces_same_sender_new_id_for_foreign`、`close_is_owner_checked`；harness S3/S4/S5/S6；0015 复跑同判 |

### 通知/SNI 图片（M2 行，处置）

**无图片解码路径 → 数值未知，不虚构。** M2 交付的 SNI host 仅消费
`IconName`/`Title` 文本属性（`IconPixmap` 字节数组未读取，tray 以文本
chip 呈现）；通知端 hints 仅读 `desktop-entry`（`image-data`/
`image-path` 忽略不渲染）。"任一维度超限 reject 并保留安全占位"与
"远程资源默认不取"两条契约因**不解码、不取远程**而天然满足（无消费
路径即无超限面）。首个真正解码图片的里程碑（M3 可选 wallpaper/worker
或 M4）须按 §9.3 行补实测：编码字节、解码像素/字节、解码时间 + 超限
reject/占位。这是"未测写未知"的记录，不是放宽。

### clipboard（M1 移交行，再处置）

M2 交付物（§8）仍不含 clipboard 代码路径，无可测对象；移交首个携带
clipboard 组件的里程碑（M1 表同款注记）。

## 5. 依赖闭包（观测项，§9.2 末行；ADR 0009 binary-size row 重测）

- release `m0-panel`：**708,184 B（T4.1，zbus 声明未引用被剪）→
  3,363,936 B（T4.6，SNI+DBusMenu+Notifications 实链 zbus）**，
  +2,655,752 B —— 与 ADR 0009 预言一致："true linked cost lands with
  T4.3–T4.5 wiring"。对照探针：launcher `--features dbus` 16,753,432 B
  中 zbus 链路 ≈476 KB；panel 侧增量含 zbus 全链 + smithay 弹窗/输入
  扩展，低于 10% 审查线口径的解释义务已履行（无新增外部包，见下）。
- debug `m0-panel`：72,512,304 B（T4.4）→ 80,158,280 B（观测记录）。
- launcher 双探针 byte-identical（16,277,016 / 16,753,432 B，
  sha256 见 `launcher-probes.sha256`）——T4.5/T4.6 未触碰 launcher。
- `Cargo.lock` 包数 538（v1.0.0-m1 → v0.9.4-t45 不变）：**M2 全程零新增
  依赖包**；`cargo tree -p m0-panel --edges normal --prefix none | sort -u`
  = 114（0010 用其自有方法计 111，同 lock；树已归档
  `m0-panel-deptree.txt`）。
- 结论：维持 ADR 0007/0009 既有裁决，无需触发依赖审查。

## 6. 证据索引

- 启动/激活/PSS/idle：`docs/evidence/0015-t46-m2-closeout/m2-numbers/s1…s6`
- 二进制/依赖：同目录 `binary-deps.txt`、`launcher-probes.sha256`、
  `m0-panel-deptree.txt`、`workspace-deptree-unique.txt`
- harness 全量复跑（tasklist/sni/menu/notify + T2.2）：同目录
  `run-*/`、`*-stdout.txt`、`verdict.txt`（notify 首跑 S3 时序竞态
  失败、重跑全过，见 verdict 注记）
- §9.3 行为证据：`docs/evidence/0014-t45-notify/run-notify/`
  （T4.5 固化）+ 0015 复跑
