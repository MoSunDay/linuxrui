# 发布后 VM 实测：m0-shell 1.3.0 UI 运行状态确认 + 与 XFCE 4.18 的窗口功能/资源对照（evidence 0028）

日期：2026-12-06（宿主 CST；下文时间均为 UTC）· 对象 = tag `v1.3.0-m4` 的 deb
`m0-shell_1.3.0-1_amd64.deb`（`857e49e5…db78`，evidence 0027 `packaging/`）。同一台一次性
VM（4 vCPU / 8 GiB / Debian 12）内先以 A = sway 1.7 + m0-panel 跑 UI 走查与测量，再装
XFCE 4.18 以 B = Xvfb `:99` + `startxfce4` 跑同一套走查与测量，用于回答「窗口功能是否对齐
XFCE、资源是否小于 XFCE」。本目录五个编号节：（一）环境与方法；（二）资源对照；（三）窗口
功能矩阵；（四）截图与像素核验；（五）`ci/` 远端 Actions run #14。判读文档：
`docs/verification/2026-12-06-vm-ui-xfce-compare.md`。

## 结论速览

| 项 | 结果 | 证据 |
| --- | --- | --- |
| deb 在 VM 内的运行状态 | sway 会话 `exec m0-panel` 启动即 `TASKLIST_OK n=0` / `NOTIFYD_OK` / `SNI_WATCHER_OK host=self` / `CONFIG_FALLBACK kind=missing`（无用户配置 → 默认值）；走查期间任务列表、通知事件均有日志（`TASKLIST_CHANGED n=1→2→3→2→1`、`NOTIFY_ADDED` → `NOTIFY_EXPIRED`）；journal 内 6 次启动 / 6 次停止全部 `Deactivated successfully`，无 panic | `A/journal-m0-panel.txt` |
| 内存 / 进程数 | 空闲 PSS **28.6 MB / 5 进程 / 13 线程** vs XFCE **297–331 MB / 26 进程 / 78–87 线程**（约 1/10）；两个终端窗 54.6 vs 366.1 MB | `A/measure-A*.txt`、`B/measure-B*.txt`、`transcript-only-measures.txt` |
| 空闲 CPU | **不占优**：m0 会话 0.55–0.60% 单核 vs XFCE/Xvfb 0.18–0.25%。差值来自 sway headless 合成器的 ~60 Hz 定时器（去掉面板仍 0.467% / 62 ctx/s），面板自身 0.05–0.07% | `A/measure-A-sway-only-no-panel.txt`、（二）注 2 |
| 窗口功能 | 对齐 8 项：焦点 / 移动 / 调整大小 / 浮动 / 全屏 / 工作区 / 关闭 / scratchpad ✓；**无最小化、无 Alt-Tab、无显示桌面、无卷起、无最大化命令**（窗口管理按计划 §3 委托 sway，不复制 xfwm4 功能面；新窗默认平铺，属设计差异） | （三）、`A/sway-ops.txt`、`B/xfce-ops.txt` |
| UI 元素 | 面板（标签 / UTC 时钟 / 3 px accent / 任务芯片 / 托盘 / 通知指示）、m0-launcher、m0-settings、通知弹层均按设计出现，几何与像素可核 | （四）、`screenshot-pixel-diffs.txt` |
| 远端 Actions run #14（`e7d003e`，push） | conclusion=success，三 job 全 success；注解每 job 仅 1 条 Node.js 20 弃用 warning（非阻塞） | `ci/run-14-summary.txt` |

## （一）环境与方法

- VM：一次性 overlay `m4-vm-xfce`（基础盘未动），Debian 12.15 / kernel 6.1.0-57-cloud-amd64，
  4 vCPU / 8 GiB。本次新装 `foot 1.13.1`、`fonts-dejavu-core`、`m0-shell 1.3.0-1`（`dpkg -i`
  干净，`dpkg --audit` 空），随后为对照安装 `xfce4 4.18` 元包（含 xfwm4 4.18.0、
  xfce4-panel 4.18.2、xfce4-session 4.18.1、xfdesktop 4.18.1、xfce4-settings 4.18.2、
  xfce4-notifyd 0.7.3、xfconf 4.18.0、Thunar 4.18.4）+ `xvfb`、`x11-apps`、`wmctrl`、
  `xdotool`、`libnotify-bin`、`xfce4-terminal 1.0.4`，共 349 个新包（默认 recommends；宿主
  `logs/apt-xfce.log` 的 `Setting up` 计数）。全部装完后共 841 个包，版本号：`guest-facts.txt`。
- 会话 A（`scripts/sess-sway.sh`）：`systemd-run --unit=m0-shell -p User=m4` →
  `dbus-run-session -- sway --unsupported-gpu -c config`；config 见 `scripts/sway-config`
  （HEADLESS-1 1920x1080、`exec m0-panel`、`$mod+s` m0-settings、`$mod+d` launcher、
  m0-settings 浮动规则）。sway 启动日志里的 `drmGetDevices2 failed` / 无 DRM backend /
  `Failed to start Xwayland`（客户机无 Xwayland）均与对照无关（`A/journal-m0-panel.txt`）。
- 会话 B（`scripts/sess-xfce.sh`）：units `xfvfb`（`Xvfb :99 -screen 0 1920x1080x24 -nolisten
  tcp -ac -noreset`）+ `xfce-sess`（`XDG_RUNTIME_DIR=/tmp/m0sess/xdg-b`，`dbus-run-session --
  startxfce4`），XFCE 默认配置（首次启动自动生成）。常驻：xfwm4、xfce4-panel（顶栏 + 底部
  dock）、xfdesktop、xfsettingsd、Thunar --daemon、xfce4-notifyd、xfconfd、xiccd、tumblerd、
  gvfs×4、at-spi×2、dconf-service、ssh-agent、2×dbus-daemon；pulseaudio 由面板插件按需拉起后
  自行退出（未计入）；light-locker 因无 logind 会话退出（未计入）。xfce4 安装额外拉起的系统
  服务 avahi-daemon / colord / polkit / rtkit-daemon / udisks2 / upower 单独计量。
- 测量：`scripts/measure.py <label> <秒> <unit…>`，枚举各 unit 的 `cgroup.procs`，读
  `/proc/<pid>/stat`（窗口内 utime+stime → 单核百分比、上下文切换率）与 `smaps_rollup`（PSS、
  RSS），窗口 60 s（`A-sway-only-no-panel` 为 30 s），输出 `measure-<label>.txt/.json`。每个
  状态前后的 `free -m` 在 `A/`、`B/free-samples.txt`。
- 走查：A 经 `swaymsg` IPC（`scripts/ops-a.sh`），B 经 `wmctrl` / `xdotool` / `notify-send`
  （`scripts/ops-b.sh`），每步 rc 与回执写入 `A/sway-ops.txt`（187 行）、`B/xfce-ops.txt`
  （133 行）。截图：A 用 `grim`（PNG），B 用 `xwd -root` → 宿主 `convert` 转 PNG → JPEG q68
  1920x1080（控制目录体积 ≤ 1 MB）。像素核验用 ImageMagick difference（阈值 5%）求差异包围盒，
  结果在 `screenshot-pixel-diffs.txt`。

## （二）资源对照（PSS kB，60 s 窗口，CPU 为单核百分比）

| 状态 | A：sway + m0-panel | B：XFCE 4.18 on Xvfb |
| --- | --- | --- |
| 空闲，全新会话 | 5 进程 / 13 线程；PSS **28,582**；RSS 41,328；CPU 0.550%；ctxt 65.0/s（`A/measure-A.txt`，sway 19,742 + panel 7,173 + dbus 964 + dbus-run-session 424 + sh 279） | 26 / 87；PSS **331,168**；RSS 734,808；CPU 0.217%；ctxt 11.45/s（`B/measure-B.txt`，xfwm4 合成开启）。首个会话 26 / 78；297,295；655,824；0.250%；11.4/s（仅控制台转录，`transcript-only-measures.txt`；xfwm4 合成未取得，见注 4） |
| 两个终端窗口 | 11 / 27；**54,551**；97,344；0.600%；65.0/s（`A/measure-A2.txt`，两 foot 平铺各半） | 28 / 81；**366,106**；810,832；0.184%；11.47/s（`B/measure-B2.txt`，两 xfce4-terminal） |
| 关窗后空闲 | 5 / 13；**29,130**；43,544；0.567%；65.0/s（`A/measure-A3.txt`） | 25 / 76；**350,443**；764,148；0.184%；11.45/s（`B/measure-B3.txt`；xfwm4 50,892、xfdesktop 50,914、Xvfb 101,411） |
| 仅合成器（30 s） | sway 单独（去掉面板）：1 / 1；21,626；CPU 0.467%；62.0/s（`A/measure-A-sway-only-no-panel.txt`） | —（xfwm4 不脱离会话运行） |
| 装桌面带来的系统服务 | 无 | avahi-daemon / colord / polkit / rtkit-daemon / udisks2 / upower：7 / 19；23,602（`B/measure-B-sysdaemons.txt`；清单 `B/services-after.txt`） |

B 空闲逐进程（`B/measure-B.txt`）：Xvfb 92,048；xfwm4 47,274（12 线程）；xfdesktop 41,077；
xfce4-session 36,342；xfce4-panel 16,362 + 插件 notifi 11,017 / pulseaudio 9,423（CPU 0.167%）/
action 9,340 / systray 6,815；tumblerd 9,937；Thunar 8,905；xfsettingsd 7,435；
gvfs-udisks2-volume-monitor 7,381；at-spi ×2 8,747；xiccd 4,087；gvfsd-trash 3,965；
xfce4-notifyd 3,513；gvfsd / gvfsd-metadata / dconf-service 3,294；xfconfd 1,178；ssh-agent 1,109；
dbus-daemon ×2 1,602；dbus-run-session 317。

注：

1. **内存与进程数的优势明确且三个状态一致**（≈ 1/8–1/10），不依赖单次采样：A 侧各会话的
   空闲总值 28.3–29.1 MB（含仅存转录的 A4/A5；关窗后 27.6–29.1 MB），B 侧 2 个全新会话 297 / 331 MB。
2. **空闲 CPU 不占优**。sway 1.7 headless 后端在无任何窗口时仍按 ~62 次/s 的定时器节奏工作
   （0.47–0.53% 单核），m0-panel 仅 0.05–0.07%（2 ctx/s，1 Hz 时钟）。B 侧空闲时无人重绘
   （11 ctx/s，仅 xfce4-panel 的 pulseaudio 插件 0.17%）。两侧「显示后端」不同（Wayland 合成器
   直出 vs Xvfb 帧缓冲），该指标**不能外推到真实 DRM/KMS 输出**，真实硬件上的空闲 CPU 未测。
3. **B 的数字是下界**：Xvfb 无 GPU、无 EDID（xiccd「EDID is empty」）、无声音服务常驻、
   light-locker 退出；但 at-spi、gvfs、tumblerd 等默认常驻进程均已计入。
4. **合成器状态**。第二个全新会话（`B/measure-B.txt`）：`XGetSelectionOwner(_NET_WM_CM_S0)`
   = 0x600122 = `_NET_SUPPORTING_WM_CHECK` 同一窗口 → xfwm4 持有合成器选择（`B/cm-owner.txt`，
   查询脚本 `scripts/cmowner.py`）；xfconf `/general/use_compositing=true`
   （`B/xfconf-xfwm4-general.txt`）；日志 `Unsupported GL renderer (llvmpipe…)`
   （`B/journal-xfce-session2.txt`）。关闭合成后选择 owner=0（`B/cm-owner-nocomposite.txt`），
   重新开启后再次取得，但内存不回落（xfwm4 56,349；总 335,845，`B/measure-B-nocomposite.txt`，
   tumblerd 空闲退出故 25 进程）→ 不能用切换来单独量化合成成本。首个会话 xfwm4 仅 12,704 kB
   且启动日志 `Another compositing manager is running on screen 0`（`B/journal-xfce.txt`），
   297 与 331 MB 之差主要在此。`B/xprop-root.txt` 中 `_NET_WM_CM_S0:  not found` 是 xprop 把它
   当作根窗口属性查询的结果，**不是**有效的合成器检测，以 `cm-owner.txt` 为准。
5. m0-panel 的 PSS 在会话间有 5.3–7.2 MB 波动（安静会话 7.17–7.19 MB；走查后 5.3 MB；CI 基线
   5,334 kB），原因未查明。
6. 截图环境差异：A 为合成器直出，B 为 Xvfb 帧缓冲；B 在窗口变化后 xfdesktop 区域偶有不重绘
   的黑区（b11 / b13 / b15 可见），与功能判定无关——功能判定以 wmctrl / xdotool 回执 + 像素
   差分区域为准。走查顺序已调整为先拍应用类截图。

## （三）窗口功能矩阵（A = sway 1.7 + m0-shell 1.3.0；B = xfwm4 4.18 / XFCE 默认配置）

| 功能 | A：sway + m0-shell | B：xfwm4 / XFCE | 证据 |
| --- | --- | --- | --- |
| 新窗默认布局 | 平铺（两 foot 左右各半） | 浮动，xfwm4 自动摆放（W1 817x483@(10,85)，W2 @(837,85)） | a2 / b6 |
| 焦点切换 | `focus left` rc=0；面板活动芯片下划线 x512..573 → x434..495 | `xdotool windowactivate --sync` rc=0 | a3 / `xfce-ops.txt` |
| 移动 / 调整大小 | `resize shrink width 200 px` rc=0：704x502@(608,311) → 504x502@(708,311)（平铺树重排） | `wmctrl -e` rc=0：W1 → 左半、W2 → 右半（b8，截图未收录） | `sway-ops.txt` / `xfce-ops.txt` |
| 键盘平铺到半屏 | 默认行为（平铺） | `xdotool key super+Right` 无效果（b7 与 b6 逐像素相同） | `screenshot-pixel-diffs.txt` |
| 浮动 | `floating toggle` rc=0；m0-settings 按配置规则浮动 480x420@(720,351) | 默认浮动 | a5 / a8 |
| 最大化 | **无**（无命令、无默认按键；浮动窗只能 resize） | `wmctrl -r -b add,maximized_vert,maximized_horz` rc=0 | b9 |
| 全屏 | `fullscreen toggle` rc=0；面板被盖住（accent px 5884 → 0） | `wmctrl -r -b add,fullscreen` rc=0 | a6 / b10 |
| 最小化 / 还原 | **无**（sway 无最小化概念；面板虽跟踪 `STATE_MINIMIZED` 但不会收到） | `xdotool windowminimize` / `windowmap` rc=0 | b12 |
| 显示桌面 | **无** | `wmctrl -k on/off` rc=0 | b14 |
| Alt-Tab 切换器 | **无**（最小配置无按键绑定；sway 无内建切换器） | `xdotool keydown alt+Tab` 弹出 xfwm4 cycle 窗 | b15 |
| 卷起（shade） | **无** | `wmctrl -r -b add,shaded` rc=0 | b11 |
| 工作区 | 按需创建（空闲仅 `1`，走查后树内 `1`、`2`）；`move container to workspace 2` / `workspace 2` / `workspace back_and_forth` rc=0 | 4 个；`wmctrl -r W1 -t 1` / `-s 1` / `-s 0` rc=0 | a4 / b13、`tree-a-final.json`、`workspaces-a.json`（空闲快照）、`desktops.txt` |
| 隐藏 / 唤出 | `move to scratchpad` / `scratchpad show` rc=0 | 无对应（以最小化代替） | a7 |
| 关闭 | `[criteria] kill` rc=0 | `wmctrl -c`（graceful close）rc=0 | 两份 ops 日志 |
| 面板 | m0-panel 42 px 顶栏：`M0 PANEL :: HEADLESS-CORE LAUNCHER` 左、UTC 时钟右、3 px accent 底边、任务芯片（活动芯片 2 px accent 下划线）、SNI 托盘、通知指示；全屏时被盖住 | xfce4-panel：27 px 顶栏（workarea 0,27 1920x1053）+ 底部 306x49@(807,1031) dock；插件 systray / pulseaudio / notification / actions | a1 / b1、`xfconf-panel-values.txt`、`xwininfo-tree.txt` |
| 应用启动器 | m0-launcher 弹层 480x400@(720,96)（`$mod+d`） | xfce4-appfinder 580x422@(680,400) | a9 / b3 |
| 设置 | m0-settings 浮动窗 480x420（`$mod+s`） | xfce4-settings-manager 640x500@(645,319) | a8 / b2 |
| 通知 | notifyd 弹层 360x106@(1560,42)；面板通知指示芯片 x442..565；日志 `NOTIFY_ADDED id=1` → `NOTIFY_EXPIRED id=1` | xfce4-notifyd 弹窗 277x62@(1627,43) | a10 / b4 |

判定（对齐 / 设计上不对齐 / 差距）与建议见判读文档 §3。

## （四）截图与像素核验

A（grim，PNG 1920x1080，原生）：`a1-idle`（面板 5760 px accent = 1920×3）、`a2-two-windows-tiled`、
`a3-focus-left`（活动芯片下划线位移）、`a4-workspace-2`、`a5-floating`、`a6-fullscreen`
（accent 0 px → 面板被盖住）、`a7-scratchpad-show`、`a8-settings`、`a9-launcher`、
`a10-notification`（弹层区 x1560..1919,y42..147；面板指示芯片 x442..565,y14..27）。
B（xwd → JPEG q68 1920x1080）：`b1-idle`、`b2-settings`、`b3-appfinder`、`b4-notification`
（弹窗 x1627..1903,y43..104）、`b6-two-terminals`、`b9-maximized`、`b10-fullscreen`、
`b11-shaded`、`b12-minimized`、`b13-workspace-2`、`b14-show-desktop`、`b15-alt-tab-cycle`。
未收录：b5-one-terminal、b7-tile-right-attempt（与 b6 逐像素相同）、b8-two-terminals-placed、
b16-after-close（体积控制；结论不依赖它们）。差异包围盒全表：`screenshot-pixel-diffs.txt`。
其余事实文件：`A/tree-a-final*.json`、`A/workspaces-a.json`、`A/sway-facts-a.txt`（swaymsg
version / outputs / seats / inputs / binding_modes / config）；`B/wm-xfwm4.txt`（`wmctrl -m`）、
`B/desktops.txt`（`wmctrl -d`）、`B/xwininfo-tree.txt`、`B/xprop-root.txt`、
`B/xfconf-*.txt`（xfwm4 general / panel values / session values）、`B/journal-xfce*.txt`。

## （五）ci/——远端 Actions run #14（`e7d003e`，push，2026-12-06 05:43:45Z → 05:48:11Z）

- `run-14.json`：`GET /repos/MoSunDay/linuxrui/actions/runs/47614456572`（未认证 REST）；
  `jobs-14.json`：`…/runs/47614456572/jobs`；`annot-run-14.json`：三个 job 的
  `/check-runs/<id>/annotations`（按 job 名归并为一个对象）。
- `run-14-summary.txt`：摘要——`no-x11-client` 05:43:49Z → 05:46:14Z、`supply-chain` →
  05:48:04Z、`test`（fmt / clippy -D warnings / test / harness 11 组）→ 05:48:11Z，全部
  completed/success；注解每 job 仅 1 条同类 Node.js 20 弃用 warning，无 error。
- 该 run 对应 evidence 0027 的收口提交 `e7d003e`（0027 的 sha256 清单已冻结，故记入本目录）。
