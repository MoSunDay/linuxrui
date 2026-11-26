# T6.9 suite 2：D1a 事件化后的固定 VM 全量复测 + M4 收尾留档

日期：2026-11-24 · 代码 `1f6dcd5`（D1a `7e3a878`）· 数据 /data/caches/m4/
measure3-deb12.tar.gz（sha256 见 build/sha256.txt；suite 1 原包
measure-deb12.tar.gz / suite 1b measure2-deb12.tar.gz 原位保留）

环境：m4-vm-deb12（Debian 12，kernel 6.1.0-56-cloud-amd64，CONFIG_HZ=250，
4 vCPU / 8 GiB，rustc 1.97.1 --locked --offline 重建 8m10s，产物 sha256 见
build/SHA256SUMS.vm）；sway headless 1920x1080 + pixman；会话总线 m0run
（dbus-run-session）。脚本 scripts/m4/：vm-build.sh → vm-pull.sh →
vm-measure.sh（m1/m2/m3-measure.sh + m4-idle-600/cycles-100/settings-pages
+ idle-attribution.py）。stages.txt：**13/13 rc=0**（原文误写 14/14，以 stages.txt 13 行为准）（07:27–07:42 本机时间）。

## suite 2 结果（§9.2 全行，P50/P95 ms，n=30）

| 行 | suite 2（D1a 后） | suite 1（0022） | 预算 | 判定 |
| --- | --- | --- | --- | --- |
| launcher warm | 81.2 / 86.3 | 80.7 / 91.4 | ≤150/250 | PASS |
| launcher cold | 190.6 / 219.0 | 187.7 / 210.7 | ≤400/700 | PASS |
| launcher 常驻 PSS（m1 S3） | 12,203 kB（Rss 15,264，1 线程） | — | ≤50 MiB | PASS |
| panel warm / cold | 32.8 / 34.4；75.7 / 79.8 | 27.7 / 34.4；67.1 / 72.0 | ≤250/400；≤600/900 | PASS |
| 通知 warm / cold | 25.3 / 27.6；67.6 / 70.3 | 72.7 / 76.5；109.9 / 116.7 | cold ≤600/900 | PASS |
| panel 常驻 PSS（m2-s5，SNI 洪泛前后） | 4981 → 4973 kB（added 12 / rate_drop 96 / evicted 4，VmHWM 5224；11 线程） | 4870 → 4887 | ≤60 MiB | PASS |
| m2-s6 60 s idle 观测（ctxt） | **120 次/60 s = 2.0/s**（主线程时钟重绘往返） | 2378 次 = 39.6/s | 观测 | — |
| settings warm / cold | 32.6 / 33.6；82.0 / 90.2 | 33.4 / 39.5；79.1 / 89.3 | ≤200/350；≤500/800 | PASS |
| settings PSS（m3-s3） | 4394 kB；Escape 退出码 0、进程消失 | 4390 | ≤70 MiB | PASS |
| 100 次循环净增 PSS | **0 KiB**（4602 → 4602），残留进程 0，92 s | 0 KiB，91 s | ≤5120 | PASS |
| settings 逐页 PSS | home 4391 / nav 5599 / diag 5608 / diag-back 5609 KiB | 4380 / 5672 / 5702 / 5593 | ≤70 MiB | PASS |
| 10 min idle CPU | **0.0833%** 单核（50 jiffies / 600.007 s，HZ 自校准 100） | 0.2120%（0022 口径；同口径应为 0.530%，见勘误） | ≤0.1% | **PASS** |
| 10 min idle 唤醒 | **5.997/s**（3598 次/600 s） | 63.51/s（38105 次） | ≤2/s | **FAIL** |

## idle 残余唤醒归因（idle/attribution.txt，perf sched:sched_waking 600.007 s）

总计 3598 次 = 5.997/s（suite 1 38105 次的 1/10.6）；按目标线程：

- 主线程 m0-panel（tid 22542）1200 次 = 2.000/s：**1 Hz 时钟重绘定时器
  （waker=swapper）600 次 + 每次重绘的 sway 回包（waker=sway）600 次**；
  到达间隔直方图 `0.0 s ×600 / 1.0 s ×599`（每秒一对）。
- `blocking-1`（tid 22550）1199 次 = 1.998/s、`blocking-2`（tid 22552）
  1199 次 = 1.998/s，waker 全部为 swapper：**zbus 5.19.0 经 `blocking`
  1.7.0 线程池**做 unix socket 的一次性阻塞任务（`peer_credentials`/
  `close`，zbus `connection/socket/unix.rs`），该池的空闲线程
  `cvar.wait_timeout(500 ms)` 永不退出（`thread_count ≤ thread_limit`
  即保留）→ 每线程恒定 2 Hz。perf-script.txt 原始行：
  `sched:sched_waking: comm=blocking-1 pid=22550`（证据随附 idle/ 目录，
  39 MB 原件留在 measure3-deb12.tar.gz）。
- 外部事件 5 次（unattended-upgrades 2、sshd 2、systemd-journal 1）=
  0.008/s；周期 UI = 主线程 2.0/s；依赖内部定时 = 4.0/s。
- CPU 50 jiffies：主线程 42（user 21 + sys 21）、blocking-1/2 各 4、其余 0。
- 线程无 churn（idle/thread-churn.txt 空），10 线程全程稳定；idle PSS 4509 kB。

### 判读

- D1a 达成的设计目标：两条 50 ms 轮询（~40/s）与其驱动的 sway 往返
  （~20/s）全部消失，CPU 回到预算内（0.0833% ≤ 0.1%）。
- 唤醒预算 ≤2/s **仍未达**：残余 6.0/s 中 4.0/s 来自 zbus → `blocking`
  线程池的依赖内部空闲定时器（非本项目代码、`BLOCKING_MAX_THREADS` 亦
  不能消除——limit=1 时线程仍不退出且有两个并发阻塞任务），2.0/s 来自
  周期 UI 时钟（1 Hz 定时 + 回包）。即使时钟不计，4.0/s 仍超预算；
  本批约束（零新增 crate、预算不放宽）内无可行修复 → **交 D1 裁决**
  （候选：zbus 切 tokio 执行器 / 接受并重定基线 / 其他），见
  `docs/verification/2026-11-24-t69-m4-closeout.md`。

## 勘误：suite 1 idle CPU 单位（0022 的 0.2120%）

0022 以 HZ=250 换算 318 jiffies。`/proc/<pid>/stat` 的 utime/stime 单位是
USER_HZ=100（与 CONFIG_HZ 无关）——VM 内 1 s 自旋实测 utime 增量 100.0
（CONFIG_HZ_250=y），本轮脚本自校准亦得 100.0。按同口径 suite 1 应为
318/100/600.008 = **0.530%**（判定仍 FAIL）；suite 2 的 0.0833% 以 100 Hz
计，无误。本目录 idle/cpu-summary.txt 与 stage.log 留档自校准行。

## 附：打包验收（packaging/）

`packaging/`：`verify.log`（deb）、`verify-rpm.log`（rpm）均 PASS；`SHA256SUMS`
（deb `638bf724…` 7,471,024 B / rpm `913629e7…` 10,907,080 B，均 1.3.0-1 候选，
`PKG_VER=1.3.0`，输入 = build/SHA256SUMS.vm 的 deb12 二进制；rpm 为交叉构建）；
`vm-install-acceptance.log`（deb12 VM `dpkg -i` → 同版本重装 → `-r` → `-P`，
`dpkg --audit` 清洁）。判读与限制见 `docs/verification/2026-11-24-t66-packaging.md`。

## 附：宿主回归（debug 构建，T6.3 harness 11 组）

`host-harness/verdicts-final.txt`：run/panel/m2-tasklist/m2-sni/m2-menu/
m2-notify/launcher/m3/fault-matrix/t53-ink/t54 全 EXIT=0（07:02–07:06）。
m2-notify S8 evictions=6、S8 逐出后空、S9 ephemeral、S10 名字冲突退出、
S11 notify-only 退出+重激活全过（`host-harness/m2-notify-summary.txt`）。
前两轮（round1/round2/round3）捕获的两处 D1a 回归（NOTIFY_EXPIRED 令牌
丢失、Changed 无人接收致 ticker 永久阻塞）均已修复后复跑，记录见
`features/changelog/2026-11-24/t69-d1a-panel-event-loop.md`。

## 附：构建与门禁留档

- `build/`：build-deb12.log（8m10s，rustc/cargo 1.97.1）、SHA256SUMS.vm、
  ldd-all.txt（与 suite 1 构建闭包集合一致，仅 ASLR 地址不同）、
  sha256.txt（vendor-m0.tar.gz 712eb8fc…、measure3-deb12.tar.gz）。
- `gates/`：宿主 §10.2 门禁输出（fmt/clippy/test/audit/deny/tree/ldd），
  结果汇总见 `docs/verification/2026-11-24-t68-ci.md`。
