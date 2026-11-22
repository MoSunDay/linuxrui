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

| 行 | 结果 | 判定 |
| --- | --- | --- |
| launcher warm/cold | P50 47/…（m1，suite 1 rc=0） | 见 m1 目录 |
| panel warm/cold、notify warm/cold、resident、s6 | 全 rc=0（suite 1） | 见 m2-* |
| settings warm 45.3 / cold 224.5ms、PSS | 全 rc=0（suite 1，m3-*） | PASS（沿用） |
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

CPU 318 jiffies/600.008s（user 142+sys 176，HZ=250 自校准）= 0.2120%。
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
