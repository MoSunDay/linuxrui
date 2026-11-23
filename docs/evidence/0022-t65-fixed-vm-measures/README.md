# T6.5 固定 VM 量化（§12 第 8 项，§9.1/§9.2）

日期：2026-11-22 · 数据 /data/caches/m4/measure-deb12.tar.gz（suite 1）、
/data/caches/m4/measure2-deb12.tar.gz（suite 1b 重测）、分析快照
analysis/（本目录随附）

环境：m4-vm-deb12（Debian 12 cloud，kernel 6.1.0-56-cloud-amd64，
CONFIG_HZ=250，4 vCPU，rustc 1.97.1 --locked --offline 构建）；
sway headless 1920x1080 + pixman；会话总线以 m0run 起（dbus-run-session）。
测量脚本 scripts/m4/：m4-idle-600.sh / m4-cycles-100.sh /
m4-settings-pages.sh + idle-attribution.py（唤醒归因单一事实源）。

## suite 1 / 1b 结果（stages.txt 全 rc=0 于 1b；idle 为 1b 数据）

| 行 | 结果（固定 VM，P50/P95 ms，suite 1） | 判定 |
| --- | --- | --- |
| launcher warm | 80.7 / 91.4（预算 ≤150/250，m1） | PASS |
| launcher cold | 187.7 / 210.7（预算 ≤400/700） | PASS |
| panel warm / cold | 27.7 / 34.4；67.1 / 72.0（预算 ≤250/400；≤600/900，m2-s1/s2） | PASS |
| notify warm / cold | 72.7 / 76.5；**109.9 / 116.7**（预算 cold ≤600/900，m2-s3/s4） | **PASS**（附页补判） |
| panel 常驻 PSS（SNI 扰动前后，m2-s5） | 4870 → 4887 KiB（added 12 / rate_drop 96 / evicted 4，VmHWM 5132；预算 ≤60 MiB） | PASS |
| m2 s6 60s idle 观测 | ctxt 2378 次/60s = 39.6/s（含周期 UI 时钟；归因并入下行 m4-idle） | 观测（非独立预算行） |
| settings warm / cold（VM） | 33.4 / 39.5；79.1 / 89.3（预算 ≤200/350；≤500/800，m3-s1/s2） | PASS |
| settings PSS（VM，m3-s3） | 4390 KiB（预算 ≤70 MiB）；宿主 t56 22.84 MiB，按较大者判仍 PASS | PASS |
| 100 次循环净增 PSS | **0 KiB**（预算 ≤5120），残留进程 0，91 s | PASS |
| settings 逐页 PSS（顺延项） | home 4380 / nav 5672 / diag 5702 / diag-back 5593 KiB（预算 ≤70 MiB） | PASS |
| 10 min idle（有效场景：SNI_WATCHER_OK） | CPU **0.2120%** 单核（预算 ≤0.1%）；唤醒 **63.51/s**（预算 ≤2/s） | **FAIL ×2** |

settings VM PSS 低于宿主 t56（22.84 MiB）原因：VM 最小字体集，
fonts=1（无 fontconfig 全量缓存）；预算按两者较大者判定仍 PASS。

## idle FAIL 归因（analysis/，perf sched:sched_waking 600.008s 原始计数）

总计 38105 次唤醒 = 63.507/s；按 waker：

- swapper（自 sleeping 定时器）43.64/s：主循环 TICK=50ms（20/s）+
  notifyd::ticker TICK=50ms（19.93/s）+ async-executor blocking 池
  2×1.998/s（500ms 定时）
- sway（每 tick roundtrip 的 sync 回包）19.80/s —— 同样由 50ms 轮询驱动
- 外部事件（dbus-daemon）**0.013/s**；周期 UI 时钟 ≤1/s（含于主线程）
- 系统/测量噪声（sshd/awk/ps 等）合计 ~30 次 = 0.05/s

CPU 318 jiffies/600.008s（user 142+sys 176，HZ=250 自校准）= 0.2120%
（**勘误**：jiffies 单位应为 USER_HZ=100，正确值 0.530%，见文末）。
线程明细：主线程 39.58/s、notifyd ticker 19.93/s、blocking-1/2 各 1.998/s、
zbus/async-io ≈0。

## 结论

唤醒/CPU 双超预算**根因为架构常量**（crates/m0-panel/src/main.rs TICK=50ms
轮询 + 每 tick roundtrip；notifyd.rs ticker 第二个 50ms 循环），非回归、
非测量假象：外部事件唤醒仅 0.013/s。已按协议停止于本 gate，未放松预算，
处置选项（事件驱动改造 / 自适应 tick / 预算重定基线 / 记偏差发布）
待人工裁决 —— 见批末报告。suite 2（锁定重建后权威复测）同样受阻于此。

## 修复记录（本批，随本证据入库）

- headless-session.sh：sway 配置补 `for_window [app_id="m0-settings"]
  floating enable`（tiled 全屏 resize 下 settings <0.25s 断连
  broken-pipe；probe 双向验证）
- m4-idle-600.sh：HZ 自校准改用自身 utime（子进程 /proc 竞态
  FileNotFoundError）；load() 容错 '?' 行；perf 归因委托
  idle-attribution.py（sched:sched_waking + waker 归因）
- m4-{cycles,settings-pages}.sh：bus-as-m0run / pgrep 守卫（suite 1 修复）
- vendor-m4：补 form_urlencoded-1.2.3（url 2.5.9 传递依赖，
  cargo metadata/deny 验证通过），重打包 vendor-m4.tar.gz

## 附页：m2-s4 通知冷激活判定（2026-11-22 补判，§12 第 7 项遗留关闭）

suite 1 m2-s4 rc=0；原始行（measure-deb12.tar.gz →
m4-measure/m2-s4/summary.txt，n=30）：

    stage: s4-notify-cold (n=30) P50=109.920 ms P95=116.732 ms
    readiness: NOTIFYD_OK log token; GetCapabilities asserted untimed after

- 预算（§9.1）：cold P50 ≤600 ms、P95 ≤900 ms → **双 PASS**（裕量 5.5×/7.7×）。
- 对照本机基线（docs/m2-resource-limits.md §2：164.5 / 5430.7，P95 FAIL）：
  “本机离群=宿主 I/O 争用假象”的预判成立，固定 VM 上无跨线离群
  （样本 min 92.7 / max ~118 ms，分布紧凑）。
- 依 M2 表注记约定（固定 VM 复测为发布门槛）→ 本行判定 **PASS**，
  §12 第 7 项遗留（“通知 cold P95 本机 FAIL 待 M4 固定 VM 复测”）关闭。
- 范围声明：本判定仅覆盖通知冷激活预算行；§9.2 m4-idle-600 行
  （CPU 0.2120% / 唤醒 63.51/s，FAIL ×2）不受影响，处置仍待 D1 裁决。

## 勘误（2026-11-24，T6.9 suite 2 时发现）：idle CPU 换算单位

上文把 `/proc/<pid>/stat` 的 utime/stime 当作 HZ=250 换算，得 0.2120%。
该字段的单位是 **USER_HZ=100**（与内核 CONFIG_HZ 无关）：suite 2 在同一
VM 内 1 s 自旋实测 utime 增量 100.0，脚本自校准亦得 100.0
（evidence 0024 `idle/cpu-summary.txt`、`stage.log`）。按同口径 suite 1
应为 **318/100/600.008 = 0.530%**（预算 ≤0.1%，判定仍 FAIL，且更差）；
suite 2 的 0.0833%（50 jiffies）以 100 Hz 计，无误。本页其余数字不受影响。
