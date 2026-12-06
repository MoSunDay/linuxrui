# 真机会话人工 gate（v1.3.0-m4 发布签字单）

状态：**已执行——G1–G6 已于 2026-12-06（tag 后）由发布者真机执行并签字**（声明式签字、
无 §3 留档，见 §6；打 tag 时为「豁免——未执行」）· 适用：`v1.3.0-m4` 打 tag 前置条件之五（t69 §5）
执行者：MoSunDay（发布者）· 执行日期：2026-12-06（tag `v1.3.0-m4` 之后）· 构建（候选包）：`221a47d`（tree `33e0b7ad…`，= tag `v1.3.0-m4` 所含代码）

## 1. 目的与边界

本单只覆盖**自动化跑不了**的四类行为：输入法组合、屏幕阅读器、
多屏热插拔、真实登录/注销会话生命周期。自动化门禁（fmt/clippy/test/
audit/deny/固定 VM suite/打包校验）不在本单重复。

判定规则：
- 每项只能填 `PASS` / `FAIL` / `N/A`（N/A 必须写明环境原因，例如"单输出
  机器无法测热插拔"）。
- `FAIL` 不阻塞发布**仅当**发布者在 §6 书面豁免并写进 release notes 的
  "已知限制"；否则 tag 继续暂扣。
- 所有 `PASS` 必须附 §3 的证据文件名；无证据按未执行处理。

## 2. 前置条件

（2026-12-06 执行注：1–4 按发布者声明勾选——它们是执行 G1–G6 的必要条件；
环境基线（发行版 / 合成器 / IME 引擎 / 输出形态）与第 5 条的基线输出**未留档**，见 §6。）

- [x] 目标机：Debian 12 或 Fedora 43 真机/VM，**非 headless**，有真实
      Wayland 会话（sway 或 labwc，见 `deploy/README.md`）。
- [x] 安装待发布包：`sudo apt install ./m0-shell_<ver>-<rel>_amd64.deb`
      或 `sudo dnf install ./m0-shell-<ver>-<rel>.x86_64.rpm`。
- [x] `m0-panel`、`m0-launcher`、`m0-settings` 三个二进制均来自同一次
      构建且 `dpkg -V m0-shell` / `rpm -V m0-shell` 无输出。
- [x] 会话内 `echo $XDG_RUNTIME_DIR` 非空，`busctl --user` 可用。
- [ ] 记录基线：`wayland-info 2>/dev/null | head -40 > evidence/env.txt`
      与 `swaymsg -t get_outputs` / `wlr-randr` 输出。**本次未留档**（声明式签字，§6）。

## 3. 证据采集点（每项开始前先开，结束后停）

统一目录：`docs/evidence/<date>-real-session/`（新目录，随包归档）。

**本次（2026-12-06）执行未留档**：`docs/evidence/2026-12-06-real-session/` 未创建，
发布者明示接受「声明式签字」例外（§6）。

| 编号 | 采集命令 | 覆盖项 |
| --- | --- | --- |
| E1 | `journalctl --user -b -f > evidence/journal.log`（全程） | 全部 |
| E2 | `m0-panel 2>&1 | tee evidence/panel-stderr.log`（如由 sway exec 启动，改为 `journalctl --user -u m0-panel` 或重定向） | 全部 |
| E3 | `WAYLAND_DEBUG=1 m0-launcher 2> evidence/launcher-wayland.log`（一次性诊断） | G1/G4 |
| E4 | `busctl --user tree org.kde.StatusNotifierWatcher`、`busctl --user tree org.freedesktop.Notifications` | G6 |
| E5 | `grim evidence/<step>.png`（sway）/ `grim -g "$(slurp)" …` | 每个可视步骤 |
| E6 | `swaymsg -t get_outputs`、`wlr-randr` 前后各一次 | G3 |
| E7 | `loginctl session-status $XDG_SESSION_ID`、`who` | G5 |

## 4. 测试项

### G1 输入法（IME）组合与关闭

目的：验证组合态下 Esc 先提交不关闭、输入不丢字（T3.2/T3.3 IME-safe
语义在真机输入法下成立，而非仅单测）。

1. 启动 fcitx5 或 ibus（`fcitx5 -d` / `ibus-daemon -drx`），确认
   `wayland-info | grep -i input_method` 有 `zwp_input_method` v1/v2。
2. 打开 launcher（`m0-launcher`），用 Super/空格切到中文输入法。
3. 输入 `nihao`，**不要**按空格提交；观察 preedit 字符串显示在搜索框。
4. 按 `Esc` 一次：预期 **组合被提交、launcher 仍打开**。
5. 再按 `Esc`：预期 launcher 关闭，退出码 0（`echo $?`）。
6. 重开 launcher，输入 `你好` 并空格提交：预期列表按"你好"过滤，
   无重复字符、无丢首字。
7. 在 settings（`m0-settings`）任一文本框重复 3–6。

记录：步骤 4 截图 `E5`、步骤 5 的 `$?`、步骤 6 的过滤结果截图。
预期：`PASS` = 4 提交不关闭 + 5 关闭 rc=0 + 6 结果正确。

### G2 屏幕阅读器（Orca/AT-SPI）

目的：确认 panel/launcher 的可访问性暴露程度与已知限制一致，不出现
"装了 Orca 就崩/卡死"的回归。

1. `sudo apt install orca`（或 dnf），`orca --replace &`。
2. 打开 launcher 与 settings，用 `Insert+Space` 的"浏览模式"读窗口标题
   与列表项；记录能读到的控件名。
3. 连续 `Tab` 遍历 20 次，观察是否卡顿/崩溃（`journalctl` 无 panic）。
4. 若控件名不可读：如实记录为 `N/A（无 a11y 桥，见 m1-resource-limits
   §Orca 行）`，**不得**记 PASS。

预期：无崩溃 = 最低要求；可读性按实际记录，不粉饰。

### G3 多屏热插拔

目的：输出增删时 panel 重新协商尺寸、不黑屏、不残留旧 buffer。

1. 记录初始输出 `E6`。
2. 插入第二台显示器（或 `swaymsg create_output HEADLESS-2` 模拟），
   等 3 s：预期新输出出现 panel（或按配置只在主输出），旧输出不撕裂。
3. `swaymsg -t get_outputs` 再记录一次。
4. 拔掉/`swaymsg output HEADLESS-2 unplug`：预期 panel 不崩溃，
   剩余输出仍可交互。
5. 重复插拔 5 次，记录 `panel-stderr.log` 是否出现
   `CONFIGURE_FAILED` / `BUFFER_*` / panic。

预期：无 panic + 每次输出变更后仍可点击任务栏/托盘。

### G4 纯键盘导航

目的：不接鼠标也能完成启动应用、切任务、开关菜单。

1. `Super` 打开 launcher → 输入两个字符 → `Enter` 启动应用。
2. `Super+Tab`/任务栏快捷键切到另一窗口。
3. 打开托盘菜单（键盘聚焦后 `Enter`），`Esc` 关闭。
4. 打开通知弹窗后用方向键选中动作行并 `Enter` 触发。
5. 全程不碰鼠标，记录每步是否可达。

预期：5 步全部可达；任一步只能鼠标完成 → `FAIL`。

### G5 全新登录 → 注销 → 再登录

目的：验证会话级资源（单例 socket、D-Bus 名、layer-shell）在真实
login/logout 循环里正确建立与回收。

1. 重启到登录管理器（gdm/sddm/lightdm），以普通用户登录 sway/labwc。
2. 确认 panel/launcher 均自启（`pgrep -a m0-panel`），记录 `E7`。
3. 注销（`swaymsg exit` 或 compositor 菜单），回到 greeter。
4. 再次登录同一用户：预期 panel 正常出现、`m0-launcher` 单例可用、
   `busctl --user` 中 Notifications/StatusNotifierWatcher 名唯一。
5. 重复 3 次；每次记录 `journal.log` 中是否有 `SINGLETON_*`、
   `NOTIFYD_NAME_TAKEN`、`NOTIFYD_DISABLED`。

预期：3 次循环无残留进程（`pgrep -a m0-` 在 greeter 下为空）、无名字冲突。

### G6 冒烟（可选，但建议）

- 通知：`m2-notify-client` 发一条带 2 个动作的通知，点击动作 → 应用启动。
- SNI：`m2-sni-item` 注册后托盘出现芯片，移除后消失。
- 设置：改主题后 panel 立即换色（inotify live reload）。

## 5. 结果表

结果列为发布者 2026-12-06（tag 后）真机执行的**声明式签字**——无 §3 证据留档，例外与
签字见 §6；G2 按 §7 第 2 条记 `N/A`，不记 `PASS`。

| 项 | 结果 | 证据 | 备注 |
| --- | --- | --- | --- |
| G1 IME | PASS | —（无留档，§6） | 发布者真机执行；IME 引擎 / 组合键未留档 |
| G2 Orca | N/A | —（无留档，§6） | 无 a11y 桥，可读性按 §7 第 2 条记 N/A |
| G3 多屏 | PASS | —（无留档，§6） | 发布者真机执行；第二输出形态（物理 / `HEADLESS-2` 模拟）未留档 |
| G4 键盘 | PASS | —（无留档，§6） | 发布者真机执行 |
| G5 登录循环 | PASS | —（无留档，§6） | 发布者真机执行；锁屏不在 G5 范围（§7 第 1 条，顺延） |
| G6 冒烟 | PASS | —（无留档，§6） | 发布者真机执行 |

## 6. 执行记录与例外（仅发布者填写）

### 6.1 本次执行（2026-12-06，tag `v1.3.0-m4` 之后）

执行项：G1–G6 全部，发布者真机执行。
结果：G1 / G3 / G4 / G5 / G6 `PASS`，G2 `N/A`（无 a11y 桥，§7 第 2 条）；无 `FAIL`，
本单不再有需要豁免的项。
例外（对 §1 判定规则第 3 条）：本次执行**无 §3 证据留档**——未建
`docs/evidence/2026-12-06-real-session/`，§5「证据」列一律为空；发布者明示接受
「声明式签字」例外，以本节签字替代证据文件名。环境基线（发行版 / 合成器 / IME
引擎 / 输出形态）同样未留档；后续版本在真机复跑时应按 §3 补齐。
发布者签字：MoSunDay（仓库所有者；经 OpenCoder 会话裁决，无可手写签名）
日期：2026-12-06

### 6.2 历史：打 tag 时的豁免记录（2026-12-06，原文保留）

豁免项：G1–G6 全部（本单未执行，§5 结果表留空）。
理由：发布者收尾时无真机 / 无障碍测试条件，明示接受为已知限制，而非以自动化
结果代签；headless harness（sway 1.7 / 1.9，11 组）不覆盖本单四类行为。
影响面（写进 release notes 的措辞）：**人工 gate 未执行（发布者明示接受为已知
限制）**——IME 组合、Orca/AT-SPI、纯键盘、缩放/多屏热插拔、真实全新登录/注销
再登录在本版本没有人工验证记录；后续版本补做本单。
发布者签字：MoSunDay（仓库所有者；经 OpenCoder 会话裁决「全部按默认放行」，
无可手写签名） 日期：2026-12-06

## 7. 已知限制（执行前必读）

- 无可信锁屏 adapter（锁屏隐私遮罩顺延），G5 不含锁屏。
- launcher 未实现 a11y 桥，G2 的"可读"预期为 N/A，不得记 PASS。
- 单输出机器的 G3 允许 `N/A（无第二输出）`，但必须在结果表写明。
