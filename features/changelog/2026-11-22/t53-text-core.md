# 2026-11-22 T5.3 text-core：fontdb + ab_glyph 纯 Rust 文本栈（CJK 回退链 + ink 审计）

- Commit: 本批
- Scope: `crates/text-core`（新：`src/lib.rs`/`src/stack.rs`/`src/tests.rs`/
  `src/bin/text-ink-audit.rs`）、根 `Cargo.toml`（workspace.dependencies
  精确锁 + members）、`scripts/t53-ink-audit.sh`（新 harness）、
  `docs/adr/0010-text-stack-fontdb-ab-glyph.md`（新）、
  `docs/evidence/0017-t53-text-core/`、
  `docs/verification/2026-11-22-t53-text-core.md`

## What & Why

- M3 设置/i18n 需要真字体渲染：面板 5x7 位图字体是 ASCII 子集，
  zh_CN（"设置" 等）无法显示。计划 §7 写 "fontconfig 解析"，但
  fontconfig 是 C 库、无离线故事 → ADR 0010 记录偏差：改用纯 Rust
  的 fontdb 0.24.0（仅 `std` feature）做字体文件/面索引（.ttc 集合
  每面枚举），ab_glyph 0.2.32 + ab_glyph_rasterizer 0.1.10 做轮廓
  光栅化（直接喂 OutlineCurve → Rasterizer → 8-bit coverage）。
- `FontStack::from_paths` 显式路径回退链（不绑字体、不扫缓存），
  `shape()` 逐字符取首个非 .notdef 面；全链缺失 → 可见 tofu 框
  （w=0.8em h=1em 空心 1px 描边），从不 panic/跳过。限制（无连字/
  无 kerning/主面行度量/`\n`不换行）写入 crate 文档。
- `text-ink-audit` 二进制：`-o out.pgm <font>... -- text` → P5 灰度
  合成（白底黑字=255-coverage）+ 日志稳定行
  `TEXT_INK width= height= glyphs= ink=`；zh_CN ink 审计的载体。
- 依赖闭合 9 个 crate，全部已在 vendor 快照（slint 同款 fontdb/
  ab_glyph），Cargo.lock 零新增包；离线 `--offline` 构建/测试全绿。

## Evidence

- `docs/evidence/0017-t53-text-core/`：harness-stdout、latin/zh 两张
  .pgm、cargo-tree.txt（依赖闭合证明）、verdict.txt
- `docs/verification/2026-11-22-t53-text-core.md`：单测（7 过）+
  release 构建 + harness 判定（latin ink=425 / zh ink=321 / zh≥2 字形）

## Notes

- 宿主字体依赖如实标注：CJK 单测用
  `/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc`，回退链单测
  另用 DejaVuSans.ttf（latin-only 控制组）；路径缺失则 SKIP 留痕。
- 实测参考值（16px）：设=74 ink / tofu 框=54（2*(13+16)-4 周长），
  harness 阈值据此定标（latin>100、zh>200、zh>latin/2）。
- 不引入 swash/sys-locale/icu_*（后续任务）；复合整形/emoji 顺延，
  需要时另立 ADR。
