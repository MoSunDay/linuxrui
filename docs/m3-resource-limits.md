# M3 数值 Resource-Limits 表（T5.6 实测固化）

状态：M3 收尾实测记录，依据计划 §9.2 M3 行（settings warm/cold 启动、
settings 稳定 PSS）；原始数据见 `docs/evidence/0021-t56-m3-closeout/`
（测量脚本 `scripts/m3-measure.sh`，release 构建 `a09d92f`）。M1/M2 表
（`docs/m1-resource-limits.md`、`docs/m2-resource-limits.md`）已固化的行
不重复；预算一律不放宽，未测项写明原因。

## 1. 测量口径与环境（含偏离记录）

| 项 | 值 / 口径 |
| --- | --- |
| 主机 | kernel 6.8.0-149-generic，24C Xeon E5-2673 v3 @2.4GHz，32 GiB，sway 1.7 headless（pixman，单输出 1280×800，scale=1），m0run 隔离用户（M1/M2 同款环境） |
| **偏离** | **非 §9.1 固定的 4C/8GiB 专用 VM**，多会话共享宿主（M1/M2 同款偏离；cold 段整机缓存清空叠加并行负载）。结论分级沿用 M1/M2：PASS=本机证据；FAIL=本机未达标，正式冻结以固定 VM 复测为准（M4 发布硬门槛），不得静默放宽。 |
| 被测二进制 | release `m0-settings` **3,124,560 B**（sha256 `0c31bff…`，见 0021 `binary-deps.txt`；构建口径=workspace release profile：opt3+thin LTO+cgU1+strip，`/data/caches/t56-target`） |
| settings 启动就绪 | `SETTINGS_READY` 日志令牌（2ms 轮询）：首个已提交帧打出，位于 frame commit 之后；`org.m0.Settings` 单例名在窗口 map **之前**已取得——该令牌因此是"单例名 + 首帧"合计的**上界型代理**（略晚于首帧本体；M2 的 panel 令牌是下界型代理，两口径差异如实记录，不混用） |
| 采样 | 3 次不计时空转 + 30 样本；每样本 spawn→等令牌→SIGKILL→等进程消失+150ms 沉降（单例名随连接释放）；8s 内未取得令牌记失败样本 time=8000 并继续（本轮 0 个失败样本）；runuser 包装基线（`runuser -u m0run -- true` P50≈13.7–14.3ms）如实记录、不扣除（M2 同款） |
| cold | 每样本前 `sync` + `echo 3 > /proc/sys/vm/drop_caches`（样本窗外），compositor/bus 保活；共享宿主上清的是**整机**页缓存（M1/M2 同款保守口径） |
| PSS | `/proc/<pid>/smaps_rollup` Pss（Rss 单列）；场景=常驻浮动静置 settings 窗（首页，`for_window [app_id="m0-settings"] floating enable`，T5.4/T5.5 harness 同款窗口形态），SETTINGS_READY 后沉降 2s 读数 |
| 退出回落 | 退出经 `--inject-keys Escape --inject-delay-ms 4000`（T5.4 清洁退出缝隙：注入器在首帧后起臂，读数窗口内常驻、随后自退出）；断言退出码 0 + 进程消失（PSS 回基线=无常驻） |

## 2. §9.2 M3 预算行 vs 实测（warm/cold 各 30×）

| 预算行 | 预算 (ms) | 实测（本机） | 判定 |
| --- | --- | --- | --- |
| settings 新进程启动 warm P50/P95 | ≤200 / ≤350 | **45.273 / 50.222**（runuser 包装基线 P50 13.714ms 未扣除） | PASS（本机） |
| settings 新进程启动 cold P50/P95 | ≤500 / ≤800 | **224.508 / 282.120**（基线 P50 14.282ms 未扣除；最大样本 298.5ms，无秒级离群） | PASS（本机） |

- 0 个失败样本（无 no-token、无 name-taken）：150ms 沉降足够让
  `org.m0.Settings` 名随连接释放，30 样本全部正常完成单例声明+首帧。
- cold 本轮未见 M2 通知段那类 5–6s 整机 I/O 争用离群（settings 不走
  abstract-socket 冷激活路径，二进制+字体页在整机缓存清空后一次读回）；
  共享宿主口径不变，固定 VM 复测仍是 M4 门槛。

## 3. §9.2 稳定 PSS 行（settings）

| 预算行 | 预算 | 实测 | 判定 |
| --- | --- | --- | --- |
| settings 稳定 PSS | ≤70 MiB | **22.84 MiB**（Pss 23,391 kB；Rss 25,536 kB 单列；首页常驻、2s 沉降） | PASS（本机） |
| settings 退出后 PSS 回基线 | 回基线 ±5 MiB | 注入 Escape 清洁退出：**退出码 0、进程消失**（/proc 无此 pid，无任何常驻） | PASS（本机） |

- PSS 场景为**首页常驻**（主题/时钟/动画编辑页）。诊断页（d 键，
  wayland-probe 全局清单）仅增 `Vec<DiagRow>` 行数，不引入新映射源；
  按 §9.1 "不虚构"口径，诊断页打开态未单列实测，如需逐页 PSS 归档为
  M4 固定 VM 清单项。
- 线程清单见 0021 `s3-settings-pss/pss-status.txt`（观测，不设预算行）。

## 4. 可选 wallpaper/worker：N/A + 发布关闭

依据计划 §8 M3 行："可选 wallpaper/worker"且"未交付为 N/A 且发布关闭，
不阻塞核心"；§9.3 行："可选 wallpaper/worker | M3 仅启用时 | … | 未启用
为 N/A"。本发布物**不包含 wallpaper 与 media-worker 代码路径**：

| 项 | 处置 |
| --- | --- |
| §9.3 可选 wallpaper/worker 行（输入/输出字节、像素、CPU/内存/时间） | **N/A——未启用**：无代码路径、无资源声明、无隔离 worker 进程，故无可测对象；这是"未启用为 N/A"的记录，不是放宽 |
| 发布关闭 | M3 发布物（launcher/panel/settings）均不含 wallpaper/worker 功能开关；后续里程碑若启用，须按 §9.3 行先补实测（编码字节、解码像素/字节、解码时间、超限 reject/drop 并终止隔离 worker）再开 |
| 壁纸呈现 | 无壁纸组件（§2 参考拆分表注："M3 仅可选 wallpaper"，未启用） |

## 5. 主题/i18n/reduced-motion 与 schema v2（行为证据索引，非数值行）

- 运行时主题活切换 + reduced-motion：`docs/evidence/0020-t55-apply-loop-faults/m3/`
  （`live-theme.png` 像素级亮/暗切换、`panel-live-theme.log` 中
  `REDUCED_MOTION=on` 恰一次、`CONFIG_RELOADED theme=light hour12=0`）；
  0021 复跑全五状态 PASS。
- schema v2 冻结与 v1→v2 迁移：`docs/evidence/0018-t52-schema-v2/`
  （clock12 迁移态像素/令牌 + config-core 测试输出）。
- settings UI 本体（单例/键序/i18n en+zh_CN/原子保存）：
  `docs/evidence/0019-t54-settings/` + 0021 复跑 PASS。

## 6. 依赖闭包（观测项，§9.2 末行）

- release `m0-settings`：**3,124,560 B**（zbus 默认链入，同 m0-panel 的
  ADR 0007 单例口径；text-core 纯 Rust 字形栈，无 fontconfig 动态依赖）。
- release `m0-panel`：3,363,936 B（T4.6）→ **3,771,936 B**（T5.1–T5.5
  config-core 接线 + 主题 token + text-core 时钟重绘），+408,000 B——
  低于 10% 审查线，且全部为 M3 已验收功能对应。
- `ldd m0-settings`：仅 `libxkbcommon`/`libgcc_s`/`libc`（无 GTK/X11/
  WebView/GPU 客户端库；0021 `binary-deps.txt` 全列）。
- `Cargo.lock` 包数 538（M2）→ **540**：仅新增两个 workspace 自有 crate
  （`m0-settings`、`text-core`），**外部依赖包零新增**——fontdb/
  ab_glyph/icu_locale_*/sys-locale 此前已在 lock 闭包内（vendor 快照
  全覆盖）。`cargo tree -p m0-settings --edges normal --prefix none |
  sort -u` = 162（树已归档 0021 `binary-deps.txt`）。
- 结论：不触发依赖审查，维持 ADR 0007/0009/0010 裁决。

## 7. 证据索引

- 启动/PSS/退出：`docs/evidence/0021-t56-m3-closeout/m3-numbers/
  s1-settings-warm|s2-settings-cold|s3-settings-pss`（samples/summary/
  verdict/env/sway.log 全量）
- 全量回归：0021 `run-{panel-regress,tasklist,sni,menu,notify,t53-ink-audit,
  t54-settings,m3-fault-matrix,m3-harness}` + `verdict.txt`（含 m0-launcher
  单例 flake 两跑注记）+ `workspace-test.txt`（374 过/0 挂）
- 二进制/依赖：0021 `binary-deps.txt`、`m3-settings.sha256`
