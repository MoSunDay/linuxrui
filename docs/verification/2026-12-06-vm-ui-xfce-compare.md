# 发布后 VM 实测确认：m0-shell 1.3.0 的 UI 运行状态 + 与 XFCE 4.18 的窗口功能 / 资源对照

日期：2026-12-06 · 对象 = tag `v1.3.0-m4` 的发布 deb `m0-shell_1.3.0-1_amd64.deb`
（`857e49e5…db78`，evidence 0027 `packaging/`）· 证据 `docs/evidence/0028-vm-ui-xfce-compare/`
（下文简称 0028）· 关联：`docs/verification/2026-12-06-v1.3.0-m4-candidate-rebuild.md`（装卸
验收，不含运行时会话）、`docs/release-notes/v1.3.0-m4-draft.md`、
`plans/rust-lightweight-linux-gui.md` §3（XFCE 组件映射：窗口管理交给 compositor）。

## 结论

**UI 在 VM 内实际运行；资源上内存 / 进程数约为 XFCE 的 1/10；空闲 CPU 不低于 XFCE；窗口
管理功能面按设计是 sway 的能力集，与 xfwm4 相比缺 5 项（最小化、Alt-Tab、显示桌面、卷起、
最大化命令）。** 这是 evidence 0027 的 deb12 VM 装卸验收之后，第一次让**装进去的 deb**
在 VM 内起真实 sway 会话（sway 1.7-6 / libwlroots10 0.15.1-6，Debian 12 自带）并走完整套
UI 操作。全部操作经 swaymsg / wmctrl / xdotool IPC 驱动，**无人参与，不构成人工 gate**。

1. **运行状态**：`exec m0-panel` 起来即 `TASKLIST_OK n=0` / `NOTIFYD_OK` / `SNI_WATCHER_OK
   host=self` / `CONFIG_FALLBACK kind=missing`（无用户配置 → 默认值）；窗口增减驱动
   每轮走查 `TASKLIST_CHANGED n=1→2→3→2→1`，关窗后回 `n=0`；通知 `NOTIFY_ADDED id=1` →
   `NOTIFY_EXPIRED id=1`；会话 unit 多次启停（journal 内 6 起 6 停）全部 `Deactivated
   successfully`，无 panic / 退出（0028 `A/journal-m0-panel.txt`）。
2. **资源**（60 s，PSS）：空闲 **28.6 MB / 5 进程 / 13 线程** vs XFCE **297–331 MB / 26 /
   78–87**；两个终端窗 **54.6 vs 366.1 MB**；关窗后 29.1 vs 350.4 MB。
3. **空闲 CPU**：m0 会话 0.55–0.60% 单核 **高于** XFCE/Xvfb 的 0.18–0.25%；差值是 sway
   headless 合成器的 ~60 Hz 定时器（去掉面板仍 0.467% / 62 ctx/s），面板自身 0.05–0.07%。
   真实 DRM/KMS 输出下未测，不能外推。
4. **窗口功能**：对齐 8 项（焦点 / 移动 / 调整大小 / 浮动 / 全屏 / 工作区 / 关闭 /
   scratchpad 隐藏唤出）；设计上不对齐 5 项窗口行为（新窗默认平铺、最小化、Alt-Tab、显示
   桌面、卷起）+ 面板不兼容 xfce4-panel 插件；最大化命令是 1 项小差距（全屏可用）。

## 1. UI 运行状态（会话 A：sway + m0-panel）

| 项 | 观察 | 证据（0028） |
| --- | --- | --- |
| 会话启动 | `systemd-run --unit=m0-shell -p User=m4` → `dbus-run-session -- sway --unsupported-gpu`，HEADLESS-1 1920x1080，`exec m0-panel`；sway 日志仅 headless 环境噪声（无 DRM、无 Xwayland） | `A/journal-m0-panel.txt`、`scripts/sess-sway.sh`、`scripts/sway-config` |
| 面板初始化 | `TASKLIST_OK n=0`、`NOTIFYD_OK name=org.freedesktop.Notifications`、`SNI_WATCHER_OK host=self`、`REDUCED_MOTION=off`、`CONFIG_FALLBACK kind=missing` | 同上 |
| 面板绘制 | 42 px 顶栏；标签 `M0 PANEL :: HEADLESS-CORE LAUNCHER` 左、UTC 时钟右；accent 底边 1920×3 = 5760 px；有窗时活动芯片 2 px 下划线（+124 px） | `A/a1-idle.png`、`a2`、`screenshot-pixel-diffs.txt` |
| 任务列表 | 窗口增减 → `TASKLIST_CHANGED n=…`；焦点左移后下划线 x512..573 → x434..495 | `a3-focus-left.png`、journal |
| 通知 | busctl Notify → 弹层 360x106@(1560,42)，面板通知指示芯片 x442..565；6 s 后 `NOTIFY_EXPIRED` | `a10-notification.png`、journal |
| 应用启动器 / 设置 | `m0-launcher --toggle` 弹层 480x400@(720,96)；`m0-settings` 按配置规则浮动 480x420@(720,351) | `a9-launcher.png`、`a8-settings.png` |
| 全屏 | `fullscreen toggle` 后 accent 0 px → 面板被全屏窗盖住 | `a6-fullscreen.png` |
| 稳定性 | journal 内 6 次启动 / 6 次停止（5 轮 `sess-sway.sh` 会话 + 1 轮 sway-only 对照），均 `Deactivated successfully`（最后一行 06:28:30Z 为 sway-only 会话的 Stopped）；测量窗口内 `exited_during=[] started_during=[]` | journal、`A/measure-*.txt` |

## 2. 资源对照（会话 B：XFCE 4.18 on Xvfb `:99`，同一 VM）

| 状态（60 s） | A：sway + m0-panel | B：XFCE 4.18 | 证据 |
| --- | --- | --- | --- |
| 空闲，全新会话 | 5 / 13；PSS 28,582 kB；CPU 0.550%；ctxt 65.0/s | 26 / 87；PSS 331,168 kB；CPU 0.217%；ctxt 11.45/s（xfwm4 合成开启）；另一全新会话 297,295 kB（合成未取得，仅转录） | `A/measure-A.txt`、`B/measure-B.txt`、`transcript-only-measures.txt` |
| 两个终端窗口 | 11 / 27；54,551；0.600% | 28 / 81；366,106；0.184% | `A/measure-A2.txt`、`B/measure-B2.txt` |
| 关窗后空闲 | 5 / 13；29,130；0.567% | 25 / 76；350,443；0.184% | `A/measure-A3.txt`、`B/measure-B3.txt` |
| 仅合成器（30 s） | sway 单独 21,626 kB；0.467%；62.0/s | — | `A/measure-A-sway-only-no-panel.txt` |
| 桌面安装带来的系统服务 | 无 | avahi / colord / polkit / rtkit / udisks2 / upower：7 进程，23,602 kB | `B/measure-B-sysdaemons.txt` |

逐进程、合成器状态核验（`XGetSelectionOwner(_NET_WM_CM_S0)`）与全部注意事项见 0028
README（二）。要点：(a) 内存优势在三个状态上一致；(b) 空闲 CPU 不占优且归因于 sway
headless 后端而非面板；(c) XFCE 数字是下界（Xvfb 无 GPU / EDID，pulseaudio 与 light-locker
非常驻）；(d) m0-panel PSS 在会话间 5.3–7.2 MB 波动，原因未查明。

## 3. 窗口功能矩阵与判定

判定口径：**对齐** = 用户可用等价能力（由 sway 提供）；**设计差异** = 计划 §3 明确取舍
（窗口管理交给 compositor，不复制 xfwm4 / xfce4-panel 的功能面，不兼容其插件 / 配置）；
**差距** = 用户可能期待但当前没有便捷等价物的能力。

| 功能 | A：sway 1.7 + m0-shell | B：xfwm4 4.18 | 判定 | 证据 |
| --- | --- | --- | --- | --- |
| 新窗默认 | 平铺 | 浮动（自动摆放） | 设计差异（平铺模型） | a2 / b6 |
| 焦点切换 | `focus left` rc=0，芯片下划线随之移动 | `windowactivate` rc=0 | 对齐 | a3 |
| 移动 / 调整大小 | `resize shrink width 200 px` rc=0（平铺树重排） | `wmctrl -e` rc=0 | 对齐 | ops 日志 |
| 浮动 | `floating toggle` rc=0；配置规则 | 默认 | 对齐 | a5 / a8 |
| 全屏 | `fullscreen toggle` rc=0，面板被盖住 | `add,fullscreen` rc=0 | 对齐 | a6 / b10 |
| 工作区 | 按需创建（走查后 1、2）；move / switch / back_and_forth rc=0 | 4 个；`-t 1` / `-s 1` / `-s 0` rc=0 | 对齐 | a4 / b13 |
| 关闭 | `[criteria] kill` rc=0 | `wmctrl -c` rc=0 | 对齐 | ops 日志 |
| 隐藏 / 唤出 | `move to scratchpad` / `scratchpad show` rc=0 | 无（以最小化代替） | 对齐（sway 形态） | a7 |
| 最大化 | 无命令、无默认按键 | `maximized_vert,maximized_horz` rc=0 | **差距（小）**：全屏可用；需要时用户可自配 bindsym | b9 |
| 最小化 / 还原 | 无（面板跟踪 `STATE_MINIMIZED` 但 sway 不产生） | `windowminimize` / `windowmap` rc=0 | 设计差异（scratchpad 代替） | b12 |
| Alt-Tab 切换器 | 无（最小配置无按键；sway 无内建切换器） | `alt+Tab` cycle 弹窗 | 设计差异（工作区切换代替） | b15 |
| 显示桌面 | 无 | `wmctrl -k on/off` rc=0 | 设计差异 | b14 |
| 卷起（shade） | 无 | `add,shaded` rc=0 | 设计差异 | b11 |
| 面板 | m0-panel：标签 / 时钟 / accent / 任务芯片 / SNI 托盘 / 通知指示 | xfce4-panel 27 px 顶栏 + 49 px dock；外部插件 systray / pulseaudio / notification / actions | 设计差异（不兼容 xfce4-panel 插件，计划 §3） | a1 / b1 |
| 启动器 / 设置 / 通知 | m0-launcher 480x400；m0-settings 480x420；notifyd 弹层 360x106 | appfinder 580x422；settings-manager 640x500；notifyd 弹窗 277x62 | 对齐（自有实现） | a8–a10 / b2–b4 |

## 4. 边界与不能外推的结论

- 一次性 VM（4 vCPU / 8 GiB，Xvfb / sway headless），无真实输入设备、无 GPU、无声音；不替代
  `docs/verification/real-session-gate.md` 的人工 gate（#3 打 tag 时为发布者豁免的已知限制；
  tag 后 2026-12-06 已由发布者真机执行并签字，见该单 §6——本次 VM 走查**不是**其证据）。
- 空闲 CPU 的两侧「显示后端」不同（Wayland 合成器直出 vs Xvfb 帧缓冲），**不能据此判断真实
  硬件上的 idle CPU**；项目自身的 idle 预算以 §9.1 的唤醒率为准（PASS）。
- 仅 sway 1.7 / wlroots 0.15.1；wlroots 0.16 / 0.17 上的运行时表现沿用 release notes 的结论
  （0.17 由 CI harness 覆盖，0.16 未验证）。
- XFCE 侧为 Debian 12 默认配置；xfwm4 合成开启但 GL 后端被判不支持（日志 `Unsupported GL
  renderer (llvmpipe…)`），不含 GPU 合成成本。

## 5. 建议

- 文档：在用户文档中写明「窗口管理 = sway」的最小操作集（焦点 / 工作区 / 浮动 / 全屏 /
  scratchpad），并说明最小化 / Alt-Tab / 显示桌面 / 卷起不在 m0-shell 范围。
- 资源：对外只引用内存 / 进程数对比，并注明测量环境；空闲 CPU 不作为卖点。
- 真机 human gate（IME / Orca / 多屏 / 真实登录）已于 2026-12-06 tag 后由发布者真机执行并签字
  （`docs/verification/real-session-gate.md` §6，声明式、无留档）；后续版本建议在真机按 §3 留档复跑一次。
