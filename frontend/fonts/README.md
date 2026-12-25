# 自托管字体（`frontend/fonts/`）

`frontend/styles/fonts.css` 的 `@font-face` 就指向这里的 5 个 `.woff2`。

## 为什么不用 Google Fonts 外链

以前 `frontend/index.html` 直接链 `fonts.googleapis.com`（异步 `media="print"` 手法）。问题：

- **桌面 / 移动壳离线就拿不到**（内网、被墙、飞行模式）→ `--font-sans` 的 `"DM Sans"` / `"Inter"` 全落空，
  退回 `system-ui` → Linux 上常是 DejaVu Sans（笔画细、字距窄）→ 观感是「字发虚、对比差」，
  而且每台机器看到的不一样。
- 多一次第三方请求，将来 Desktop 加 CSP 还得为它开 `font-src https://fonts.gstatic.com`。

现在字体随 `frontend/dist` 一起打包（`index.html` 的 `<link data-trunk rel="copy-dir" href="fonts" />`），
离线可用、渲染一致。`copy-dir` 把本目录整体拷进 `dist/fonts/` —— **许可文本本来就该随字体分发**，
`README.md` 跟着进去也无所谓（几十行 Markdown）。

## 内容

| 文件 | 家族 | 轴 | 大小 |
|---|---|---|---|
| `dm-sans-var.woff2` | DM Sans | `wght 100–1000` | 62.7 KB |
| `dm-sans-var-italic.woff2` | DM Sans Italic | `wght 100–1000` | 76.2 KB |
| `inter-var.woff2` | Inter | `wght 100–900` | 48.4 KB |
| `jetbrains-mono-var.woff2` | JetBrains Mono | `wght 100–800` | 40.4 KB |
| `roboto-var.woff2` | Roboto | `wght 100–900` | 40.1 KB |

共 ≈ 268 KB、5 个请求（以前是 CDN 上一堆按 unicode-range 拆的静态文件）。

**为什么是单文件可变字体**：Google 对这四个家族在 `wght@<range>` 请求下返回的就是**同一个**可变字体文件
（`wght@400;500;600;700` 拿到的四个文件逐字节相同），所以按权重各存一份是白占空间；
一份 + `font-weight: 100 900` 的声明还能让本仓用到的 550 / 650 / 750 这些中间档真的落在轴上，
而不是被合成加粗。

**只取 `latin` 子集**：汉字本来就不在这几个家族里（走系统 CJK 回落，与之前一样），
`cyrillic` / `greek` / `vietnamese` 这些子集用不上，省下约 4/5 体积。

## 许可

四个家族都是 **SIL Open Font License 1.1**，许可原文各一份放在本目录
（`OFL-DMSans.txt` / `OFL-Inter.txt` / `OFL-JetBrainsMono.txt` / `OFL-Roboto.txt`）。

## 怎么更新（换了版本，或用到了新权重 / 想要新家族）

1. 取 Google Fonts 的 CSS（带变量轴范围，UA 决定它给 woff2）：

   ```bash
   curl -s -A "Mozilla/5.0 ... Chrome/126 Safari/537.36" \
     "https://fonts.googleapis.com/css2?family=DM+Sans:ital,opsz,wght@0,9..40,100..1000;1,9..40,100..1000\
   &family=Inter:wght@100..900&family=JetBrains+Mono:wght@100..800&family=Roboto:wght@100..900&display=swap" -o /tmp/gfv.css
   ```

2. 从里面挑 `/* latin */` 的块（每个家族一块），把 `url(...)` 的 woff2 下载到本目录；
   `font-weight` / `unicode-range` 两个描述符抄进 `frontend/styles/fonts.css`。
3. 许可文本：`https://raw.githubusercontent.com/google/fonts/main/ofl/<family>/OFL.txt`。
4. 同步 `frontend/styles/fonts.css` 的 `font-weight` 范围（轴范围变了要改，否则中间档会退化成合成加粗）。
5. 跑 `bash scripts/check.sh`（`check-css-tokens` 只看 `var(--x)`，不碰这里；`check-css-literals` 的新文件预算视为 0）。
