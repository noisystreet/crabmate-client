//! [`super`]（status.rs）的分段取舍 / 宽度预算 / 运行指示单测。
//!
//! 独立成文件：与 md_tests / settings_panel / render 同理，避免 status.rs 越过
//! 单文件 920 行的 fn-nloc 门禁。

use ratatui::style::Color;

use super::*;

fn base_info(api_base: &str) -> StatusInfo {
    StatusInfo {
        editor_open: false,
        workspace: None,
        api_base: api_base.into(),
        model: None,
        role: None,
        mode: None,
        thinking: None,
        running: false,
        cancel_sent: false,
        spinner: 0,
        view_offset: 0,
        search_term: None,
        search_total: 0,
        context: "—".to_string(),
        permission: None,
    }
}

/// 屏幕列区间 `[start, end)` 上的文字（按**显示列**累加，不按字节或字符下标）。
///
/// 命中区间的断言都用它：右缘运行态与 `↑N` 里有宽字符，按字符数会偏一列，而偏差
/// 恰恰是「点偏一列」那类回归的形状。
fn text_in_cols(text: &str, start: u16, end: u16) -> String {
    let (mut col, mut hit) = (0usize, String::new());
    for ch in text.chars() {
        if col >= start as usize && col < end as usize {
            hit.push(ch);
        }
        col += UnicodeWidthStr::width(ch.to_string().as_str());
    }
    hit
}

/// `view` 段恒在：聊天 `chat`、文件视图 `file`。
///
/// 段消失或时隐时现等于「想点的时候找不到」—— 它是状态栏上唯一的视图指示，
/// 也是 `Ctrl+T` 之外唯一的点击入口。
#[test]
fn view_segment_reports_chat_or_file() {
    let info = base_info("http://127.0.0.1:8080");
    let chat = status_text(&info, 200);
    assert!(chat.contains("view chat"), "{chat}");

    let mut file = base_info("http://127.0.0.1:8080");
    file.editor_open = true;
    let file_text = status_text(&file, 200);
    assert!(file_text.contains("view file"), "{file_text}");
    assert!(!file_text.contains("view chat"), "{file_text}");
}

#[test]
fn host_port_strips_scheme_and_path() {
    assert_eq!(host_port("http://127.0.0.1:8080"), "127.0.0.1:8080");
    assert_eq!(
        host_port("https://cloud.example.com/crabmate/base"),
        "cloud.example.com"
    );
    assert_eq!(host_port("  http://x  "), "x");
    // 没有 scheme 时原样保留首段，不做猜测。
    assert_eq!(host_port("localhost:9000"), "localhost:9000");
    // userinfo **不**上屏：`--api-base http://user:pass@host:8080` 曾经把凭据
    // 画在状态栈里（终端会进录屏 / 截图）。现在与 Desktop 的「连接」chip
    // 共用 `api_base_authority`，这条规则只写一次。
    assert_eq!(
        host_port("http://user:pass@127.0.0.1:8080"),
        "127.0.0.1:8080"
    );
    assert_eq!(
        host_port("https://tok:en@serve.internal:8443/prefix"),
        "serve.internal:8443"
    );
    // 认不出的基址退回原样，而不是留空：状态栈里空值读起来像「没连上」，
    // 而实际只是格式不规范——用户得看见自己填了什么才能改。
    assert_eq!(host_port("http://"), "http://");
}

#[test]
fn serve_shows_full_base_when_it_fits_and_shortens_only_when_narrow() {
    let info = base_info("https://cloud.example.com/crabmate");
    // 宽终端：完整 base（含路径前缀）可见—— TUI 里没有第二个入口能看全量 URL。
    let wide = status_text(&info, 200);
    assert!(
        wide.contains("serve https://cloud.example.com/crabmate"),
        "{wide}"
    );
    // 窄终端：退到 host:port，否则一整行只够 serve 一项。
    let narrow = status_text(&info, 40);
    assert!(narrow.contains("serve cloud.example.com"), "{narrow}");
    assert!(!narrow.contains("/crabmate"), "{narrow}");
}

#[test]
fn narrow_bar_keeps_only_the_top_priority_segment() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.model = Some("gpt-x".into());
    info.mode = Some("plan".into());
    info.search_term = Some("ab".into());
    info.search_total = 2;
    // 40 列：find(14) 之后连 `serve`(27) 都放不下 → **严格优先级**到此收手，
    // 不允许 `model` 之类的次要项插队（否则会出现「model 在、serve 没了」）。
    let text = status_text(&info, 40);
    assert!(text.contains("find"), "搜索反馈必须常驻：{text}");
    assert!(!text.contains("serve"), "serve 放不下就整体不收：{text}");
    assert!(!text.contains("model"), "更低的 model 更不该插队：{text}");
    assert!(!text.contains("conv"), "conv 应被丢弃：{text}");
}

/// 宽终端下每一段都在：本地 override 的 `*` 标记跟着值一起显示。
#[test]
fn wide_bar_lists_every_segment() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.model = Some("gpt-x*".into());
    info.role = Some("coder".into());
    info.mode = Some("plan".into());
    let text = status_text(&info, 200);
    // 宽终端预算够：`serve` 显示完整 base（TUI 里没有第二个入口能看全量 URL）。
    assert!(text.contains("serve http://127.0.0.1:8080"), "{text}");
    assert!(text.contains("model gpt-x*"), "{text}");
    assert!(text.contains("role coder"), "{text}");
    assert!(text.contains("mode plan"), "{text}");
    assert!(
        !text.contains("conv"),
        "会话 id 不上状态栏（desktop 也没有）：{text}"
    );
    assert!(text.contains("○ 空闲"), "{text}");
}

#[test]
fn serve_default_model_shows_up_without_a_mode() {
    let mut info = base_info("http://x");
    info.model = Some("deepseek".into());
    let text = status_text(&info, 200);
    assert!(text.contains("model deepseek"), "{text}");
    // 未设置的值不该凭空出现（`model ` 里没有 `mode ` 子串）。
    assert!(!text.contains("mode "), "{text}");
}

#[test]
fn search_and_view_back_segments_show_up() {
    let mut info = base_info("http://x");
    info.view_offset = 12;
    info.search_term = Some("grep".into());
    info.search_total = 2;
    let text = status_text(&info, 200);
    assert!(text.contains("find 「grep」"), "{text}");
    assert!(text.contains("↑12"), "{text}");
}

/// 窄屏滚动时回看提示优先于常驻项：它是那一瞬间唯一在变、也唯一能回答
/// 「我在哪 / 下面还有多少」的反馈，丢掉等于这次滚动没有回应。
#[test]
fn view_back_outranks_serve_on_a_narrow_bar() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.view_offset = 12;
    // 40 列：右缘 `RIGHT_W`(8) → 左区预算 32。`↑12`(3) + 分隔(3) + serve(27) = 33
    // 差一列装不下，于是让位的是 serve（滚动一停它就回来）。
    let text = status_text(&info, 40);
    assert!(text.contains("↑12"), "滚动反馈必须留下：{text}");
    assert!(!text.contains("serve"), "常驻项让位给滚动反馈：{text}");
}

/// 回看提示定宽：跨过 10 的倍数时宽度不变。
///
/// 不定宽的话 `↑9`(3 列) → `↑10`(4 列) 会让左区预算忽多忽少，临界宽度下
/// `serve` 会随滚轮闪进闪出（`view_back_outranks_serve_on_a_narrow_bar` 正是
/// 那个临界点）。
#[test]
fn view_back_width_is_stable_across_digit_boundaries() {
    let width_at = |n: usize| {
        let mut info = base_info("http://x");
        info.view_offset = n;
        view_back_text(&info).map(|s| UnicodeWidthStr::width(s.as_str()))
    };
    assert_eq!(width_at(9), width_at(10), "一位数到两位数宽度必须不变");
    assert_eq!(width_at(10), width_at(99), "两位数内宽度必须不变");
}

#[test]
fn serve_outranks_model_when_both_compete() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.model = Some("gpt-x".into());
    info.search_term = Some("ab".into());
    info.search_total = 2;
    // 60 列：find(14) + serve(27) + 分隔(3) = 44 装得下，`model` 就轮不上了。
    let text = status_text(&info, 60);
    assert!(text.contains("find"), "{text}");
    assert!(text.contains("serve"), "serve 优先于 model：{text}");
    assert!(!text.contains("model"), "model 应被丢弃：{text}");
}

#[test]
fn dropped_segments_never_truncate_the_tail() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.model = Some("gpt-x".into());
    info.search_term = Some("needle".into());
    info.search_total = 3;
    // 20 列：只够 find 独占（它自己也超宽，按宽截断），`conv` / `model` 整段丢弃，
    // 而不是被砍成半截留在行尾。
    let text = status_text(&info, 20);
    assert!(!text.contains("conv"), "丢弃是整段丢弃：{text}");
    assert!(!text.contains("model"), "丢弃是整段丢弃：{text}");
    assert!(text.starts_with("find"), "留下的应是最高优先级段：{text}");
    assert_eq!(UnicodeWidthStr::width(text.as_str()), 20, "整行铺满");
}

#[test]
fn labels_use_muted_and_values_use_fg() {
    let pal = Palette::default();
    let mut info = base_info("http://127.0.0.1:8080");
    // 至少两段才有分隔符可断言（`conv` 段移除后，单段不再插分隔符）。
    info.model = Some("gpt-x".into());
    let line = status_line(&info, 200, &pal);
    let spans = &line.spans;
    // 第 1 段是 `view`（与 Desktop 状态栈第 1 颗 chip 同序，见 `environment_segments`）。
    assert_eq!(spans[0].content, VIEW_LABEL);
    assert_eq!(spans[0].style.fg, Some(pal.muted), "label 走淡色");
    assert_eq!(spans[1].content, " ");
    assert_eq!(spans[2].style.fg, Some(pal.fg), "值走正文色");
    // 分隔符必须是极暗竖线，否则窄终端里像多了一列正文。
    assert!(
        spans.iter().any(|s| s.content == SEPARATOR),
        "缺分隔符：{spans:?}"
    );
    assert_eq!(
        spans
            .iter()
            .find(|s| s.content == SEPARATOR)
            .map(|s| s.style.fg),
        Some(Some(pal.border))
    );
}

/// 生成中右缘的字形 span。
///
/// 取尾部而不是固定下标：左区选了几段、右缘前置补了几个空格都不影响这里。
/// 只挑字形 span（不按固定步长跳），这样条里有没有格间空格都对。
fn bar_cells<'a>(line: &'a Line<'static>) -> Vec<&'a Span<'static>> {
    let tail = &line.spans[line.spans.len() - BAR_W..];
    tail.iter()
        .filter(|s| s.content.as_ref() == BAR_CELL_DIM || s.content.as_ref() == BAR_CELL_LIT)
        .collect()
}

/// 字形常量里唯一的那个字符（字形都是单字符）。
fn glyph_of(cell: &str) -> char {
    cell.chars().next().expect("字形不能为空")
}

fn dim_ch() -> char {
    glyph_of(BAR_CELL_DIM)
}

fn lit_ch() -> char {
    glyph_of(BAR_CELL_LIT)
}

/// 行尾仪器条的 6 个字形（跳过分隔空格）。
///
/// 断言形态时不能用字面串：`●` 的位置随帧号变，只有「字符合法 + 恰好一个实心」
/// 才是稳定不变式。
fn bar_glyphs(text: &str) -> Vec<char> {
    text.chars()
        .rev()
        .take(BAR_W)
        .filter(|c| *c != ' ')
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect()
}

/// 取行的前 `width` 列（按显示列切，不按字符切——`✳ 取消中` 是 8 列 5 字符）。
fn head_cols(text: &str, width: usize) -> String {
    use unicode_width::UnicodeWidthChar;
    let mut acc = 0usize;
    let mut out = String::new();
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if acc + w > width {
            break;
        }
        acc += w;
        out.push(ch);
    }
    out
}

#[test]
fn running_indicator_right_aligned_across_states() {
    let pal = Palette::default();
    let mut info = base_info("http://x");
    info.model = Some("gpt-x".into());
    let mut head: Option<String> = None;
    for (running, cancel, want) in [
        (false, false, Some("○ 空闲")),
        (true, false, None),
        (true, true, Some("✳ 取消中")),
    ] {
        info.running = running;
        info.cancel_sent = cancel;
        let line = status_line(&info, 40, &pal);
        let text = line.to_string();
        match want {
            Some(w) => assert!(text.ends_with(w), "{text} 应以 {w} 结尾"),
            // 仪器条的实心格位置随帧号变，不能写死字面串。
            None => {
                let glyphs = bar_glyphs(&text);
                assert!(
                    glyphs.iter().all(|c| *c == dim_ch() || *c == lit_ch()),
                    "应该只有仪器条字形：{text}"
                );
                assert_eq!(
                    glyphs.iter().filter(|c| **c == lit_ch()).count(),
                    BAR_BLOCK,
                    "应恰好一颗方块点亮：{text}"
                );
            }
        }
        assert_eq!(UnicodeWidthStr::width(text.as_str()), 40, "整行铺满");
        // 三态的左区必须逐字相同：右缘统一到 `RIGHT_W` 列，切换时 `serve` / `model`
        // 才不会整体平移。这是「统一宽度」要买的那一个性质。
        let now = head_cols(&text, 40 - RIGHT_W);
        match &head {
            Some(first) => assert_eq!(&now, first, "左区随状态变了：{text}"),
            None => head = Some(now),
        }
    }
}

#[test]
fn bar_cell_is_one_column() {
    // 两个字形都必须 1 列：仪器条靠「6 格 × 1 列」参与预算，
    // 任一被算成 2 列（或终端按全角渲染）右缘就会被推出屏幕。
    for cell in [BAR_CELL_DIM, BAR_CELL_LIT] {
        assert_eq!(UnicodeWidthStr::width(cell), 1, "{cell:?} 必须 1 列");
    }
    // 亮 / 灭必须等宽，否则扫描时行宽会跟着字形变。
    assert_eq!(
        UnicodeWidthStr::width(BAR_CELL_DIM),
        UnicodeWidthStr::width(BAR_CELL_LIT)
    );
}

#[test]
fn bar_block_walks_with_frame() {
    let pal = Palette::default();
    let mut info = base_info("http://x");
    info.running = true;
    // 覆盖两圈：每 `BAR_TICKS_PER_CELL` 拍，亮块右移一格。
    let mut prev_start: Option<usize> = None;
    for frame in 0..BAR_CELLS * BAR_TICKS_PER_CELL * 2 {
        info.spinner = frame;
        let start = (frame / BAR_TICKS_PER_CELL) % BAR_CELLS;
        let want: Vec<usize> = (0..BAR_CELLS)
            .filter(|i| (i + BAR_CELLS - start) % BAR_CELLS < BAR_BLOCK)
            .collect();
        let line = status_line_with(&info, 60, &pal, false);
        let cells = bar_cells(&line);
        let lit: Vec<usize> = (0..BAR_CELLS)
            .filter(|i| cells[*i].style.fg == Some(pal.accent))
            .collect();
        assert_eq!(lit, want, "第 {frame} 拍亮块应从第 {start} 格起");
        // 块长固定：单颗，不多不少。数量变化会被读成进度。
        assert_eq!(lit.len(), BAR_BLOCK, "块长应恒为 {BAR_BLOCK}");
        // 亮块必须是**单一连续段**（含环绕）：只有一个「灭→亮」的入口。
        // 散点或两段就没有可追踪的边界，平移也就读不出来。
        let rises = (0..BAR_CELLS)
            .filter(|i| {
                let cur = want.contains(i);
                let prev = want.contains(&((i + BAR_CELLS - 1) % BAR_CELLS));
                cur && !prev
            })
            .count();
        assert_eq!(rises, 1, "第 {frame} 拍亮块应是单一连续段：{want:?}");
        // 熄灭格仍要可见，否则块的边界看不出来。
        for i in (0..BAR_CELLS).filter(|i| !want.contains(i)) {
            assert_eq!(cells[i].style.fg, Some(pal.muted), "第 {i} 格应熄灭");
            assert_eq!(cells[i].content, BAR_CELL_DIM, "熄灭格应是熄灭字形");
        }
        // 起点每换一拍就前进一格（模 6）——「行进」就是这么来的。
        // 同一相位持续 `BAR_TICKS_PER_CELL` 拍，只在真的换格时比。
        if let Some(prev) = prev_start
            && prev != start
        {
            assert_eq!(start, (prev + 1) % BAR_CELLS, "起点应逐拍前进一格");
        }
        prev_start = Some(start);
    }
}

#[test]
fn bar_keeps_constant_width_across_frames() {
    // 换格不改预算：右缘宽度只由「形态」决定，状态行才不会随帧左右抖。
    let pal = Palette::default();
    let mut info = base_info("http://x");
    info.running = true;
    let mut widths = std::collections::BTreeSet::new();
    // 含极大帧号：`(spinner / 2) % BAR_CELLS` 必须对任意 usize 安全，且不改字形。
    for frame in (0..BAR_CELLS + 3).chain([usize::MAX]) {
        info.spinner = frame;
        let text = status_line_with(&info, 60, &pal, false).to_string();
        // 仪器条的实心格随帧号移动，只断言「字符合法」；位置由上面那个测试守。
        let glyphs = bar_glyphs(&text);
        assert!(
            glyphs.iter().all(|c| *c == dim_ch() || *c == lit_ch()),
            "帧 {frame}: {text}"
        );
        widths.insert(UnicodeWidthStr::width(text.as_str()));
    }
    assert_eq!(widths.len(), 1, "各帧行宽必须一致：{widths:?}");
}

#[test]
fn reduced_motion_lights_the_whole_bar() {
    let pal = Palette::default();
    let mut info = base_info("http://x");
    info.running = true;
    info.spinner = 8;
    // 动效关掉后条不扫描，改成整条常亮：静止的「全亮条」与「○ 空闲」靠形状就能分辨，
    // 也就不必再加「生成中」字样（右缘定宽是硬约束）。
    let still = status_line_with(&info, 60, &pal, true);
    let cells = bar_cells(&still);
    assert!(
        cells.iter().all(|s| s.style.fg == Some(pal.accent)),
        "静态时应整条点亮：{cells:?}"
    );
    // 亮态必须是实心方块：形状与颜色一起变，底色消失时也分得出「运行中」和「空闲」。
    assert!(
        cells.iter().all(|s| s.content == BAR_CELL_LIT),
        "静态时应整条是实心方块：{cells:?}"
    );
    // 同一份输入在开动效时变成「亮块从第 4 格起」——证明开关真的生效。
    let moving = status_line_with(&info, 60, &pal, false);
    let moving_cells = bar_cells(&moving);
    assert_eq!(moving_cells[4].style.fg, Some(pal.accent));
    assert_eq!(moving_cells[1].style.fg, Some(pal.muted));
}

#[test]
fn narrow_bar_keeps_only_the_bar() {
    // 右缘固定 8 列，窄终端也照旧：`serve` 被截断，但状态指示不会被挤掉。
    let pal = Palette::default();
    let mut info = base_info("http://long");
    info.model = Some("model-name".into());
    info.running = true;
    let text = status_line_with(&info, 16, &pal, false).to_string();
    // 窄条右缘仍是完整的 8 列（6 格 + 前导补空），只是左区被截短。
    let glyphs = bar_glyphs(&text);
    assert!(
        glyphs.iter().all(|c| *c == dim_ch() || *c == lit_ch()),
        "窄条也保留仪器条：{text}"
    );
    assert_eq!(
        glyphs.iter().filter(|c| **c == lit_ch()).count(),
        BAR_BLOCK,
        "窄条照样一颗完整方块：{text}"
    );
    assert!(!text.contains("生成中"), "生成中已不再带文案：{text}");
    assert_eq!(UnicodeWidthStr::width(text.as_str()), 16, "仍恰好铺满");
}

#[test]
fn mono_bar_falls_back_to_reversed_cell() {
    // `mono` 下所有槽都是 `Reset`，不换修饰位就完全看不出哪一格在动。
    let pal = Palette::mono();
    let mut info = base_info("http://x");
    info.running = true;
    // 4 拍 = 亮块首格前进到第 2 格（每 2 拍走一格）：2/3/4 亮，0/1/5 灭。
    info.spinner = 4;
    let line = status_line_with(&info, 60, &pal, false);
    let cells = bar_cells(&line);
    assert!(
        cells[2].style.add_modifier.contains(Modifier::REVERSED),
        "点亮格应走反色：{:?}",
        cells[2]
    );
    assert!(
        cells[1].style.add_modifier.contains(Modifier::DIM),
        "熄灭格应走 DIM：{:?}",
        cells[1]
    );
    assert!(
        cells
            .iter()
            .all(|s| s.style.fg.is_none() || s.style.fg == Some(Color::Reset)),
        "无色模式不该出现彩色 span"
    );
}

#[test]
fn mono_palette_drops_every_color() {
    // 无色模式：分段取舍与文本不变，但不再有任何一个 span 指定彩色
    // （`Palette::mono()` 的所有槽都是 `Reset`）。
    let info = base_info("http://127.0.0.1:8080");
    let line = status_line(&info, 80, &Palette::mono());
    let text = line.to_string();
    assert!(text.contains("serve"), "{text}");
    assert!(
        !text.contains("conv"),
        "会话 id 不上状态栏（desktop 也没有）：{text}"
    );
    assert!(
        line.spans
            .iter()
            .all(|s| s.style.fg.is_none() || s.style.fg == Some(Color::Reset)),
        "无色模式下不该有彩色 span：{:?}",
        line.spans
    );
}

#[test]
fn context_segment_renders_after_mode() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.context = "116.9k / 1000k (11.7%)".to_string();
    let text = status_text(&info, 200);
    assert!(
        text.contains("ctx 116.9k / 1000k (11.7%)"),
        "上下文段缺失：{text}"
    );
}

#[test]
fn context_segment_dropped_before_serve_when_budget_is_tight() {
    // 窄预算时按优先级裁剪：serve 必留，ctx 只在该留的段都装得下时才在。
    let mut info = base_info("https://example.com");
    info.context = "116.9k / 1000k (11.7%)".to_string();
    let narrow = status_text(&info, 28);
    assert!(!narrow.contains("ctx"), "窄预算不该保留 ctx：{narrow}");
    assert!(narrow.contains("example.com"), "serve 段应保留：{narrow}");
}

/// 横向状态行在任意终端宽度下都不得超宽：超了 ratatui 会折行/截断，
/// 表现就是「用量百分比溢出」把右缘运行态挤乱。
#[test]
fn status_line_never_exceeds_its_width() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.model = Some("gpt-4o".into());
    info.mode = Some("agent".into());
    // 最宽的合法值（三位整数 + 两位小数 + 95% 区间）。
    info.context = "999.9k / 1000k (99.9%)".into();
    for w in [30usize, 40, 60, 80, 100, 140, 200] {
        let text = status_text(&info, w);
        let lw = UnicodeWidthStr::width(text.as_str());
        assert!(lw <= w, "宽度 {w} 下溢出到 {lw}：{text:?}");
    }
}

#[test]
fn perm_segment_sits_right_after_view() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.permission = Some("approved".into());
    let text = status_text(&info, 200);
    assert!(text.contains("perm approved"), "{text}");
    // 显示顺序：`view` 之后紧接 `perm`（与 Desktop 右列状态栈前两颗 chip 同序），
    // 而不是排在行尾。
    let view_at = text.find(VIEW_LABEL).expect("view 段");
    let perm_at = text.find("perm approved").expect("perm 段");
    let ctx_at = text.find("ctx").expect("ctx 段");
    assert!(view_at < perm_at, "{text}");
    assert!(perm_at < ctx_at, "{text}");
}

#[test]
fn perm_segment_stays_with_a_placeholder_when_the_level_is_unknown() {
    // 老 serve（404）、这次读失败、刚切完会话还没重拉 —— 都算未知：段**常驻**、值画占位，
    // 而不是整段消失（消失会让第二行跳跃、菜单入口时隐时现）。
    let text = status_text(&base_info("http://127.0.0.1:8080"), 200);
    assert!(text.contains("perm —"), "未知也要占位常驻：{text}");
    assert!(
        !text.contains("perm approved"),
        "未知不是「配置默认档」：不猜档位：{text}"
    );
}

#[test]
fn perm_segment_is_dropped_first_when_narrow() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.permission = Some("unrestricted".into());
    // 窄到只够 `serve` 段 + 右缘指示器：最低优先级的 perm 先让位，serve 仍在。
    let narrow = status_text(&info, 24);
    assert!(!narrow.contains("perm"), "{narrow}");
    assert!(narrow.contains("serve"), "{narrow}");
}

#[test]
fn segment_cols_points_at_the_perm_columns() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.permission = Some("approved".into());
    let width = 200;
    let text = status_text(&info, width);
    let (start, end) = segment_cols(&info, width, PERM_LABEL).expect("perm 段在");
    // 命中区间必须正好是画出来的那几个字：列区间与画面同源，鼠标点击才有意义。
    // 按**显示列**累加而不是 `chars` 下标 —— 右缘运行态含宽字符，按字符数会偏。
    assert_eq!(text_in_cols(&text, start, end), "perm approved");
}

/// 未知档时 `perm` 段**仍在**、仍占列、仍可点：常驻不能只是「画出来」而命中区没了 ——
/// 那样「切会话后找不到选档入口」只是从「看不见」变成「点不动」。
#[test]
fn segment_cols_points_at_the_placeholder_perm_segment() {
    // `base_info` 没有权限投影（老 serve / 这次没读到 / 刚切完会话）。
    let info = base_info("http://127.0.0.1:8080");
    let width = 200;
    let text = status_text(&info, width);
    let (start, end) = segment_cols(&info, width, PERM_LABEL).expect("未知档也有 perm 段");
    assert_eq!(text_in_cols(&text, start, end), "perm —");
}

#[test]
fn segment_cols_is_none_when_the_perm_segment_is_dropped() {
    // 窄屏按优先级裁掉 perm：此时没有可点区域（点了不该弹菜单）。
    let mut info = base_info("http://127.0.0.1:8080");
    info.permission = Some("unrestricted".into());
    assert!(segment_cols(&info, 24, PERM_LABEL).is_none());
}

/// `think` 段同样是可点区域（窄屏底栏）：区间落在 `think 开` 那几列上。
#[test]
fn think_cols_points_at_the_switch_columns() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.thinking = Some("开".into());
    let width = 200;
    let text = status_text(&info, width);
    let (start, end) = segment_cols(&info, width, THINK_LABEL).expect("think 段在");
    let (mut col, mut hit) = (0usize, String::new());
    for ch in text.chars() {
        if col >= start as usize && col < end as usize {
            hit.push(ch);
        }
        col += UnicodeWidthStr::width(ch.to_string().as_str());
    }
    assert_eq!(hit, "think 开");
}

/// 还不知道思考模式时没有该段，也就没有可点区域（点了不该静默改状态）。
#[test]
fn think_cols_is_none_when_the_mode_is_unknown() {
    let info = base_info("http://127.0.0.1:8080");
    assert!(segment_cols(&info, 200, THINK_LABEL).is_none());
}

#[test]
fn perm_segment_shows_intent_and_effective_when_they_differ() {
    // 服务端允许意图高于生效（min 链钳制）：两个值都要出现，否则用户以为切换没生效。
    // **合成规则**（何时并列、何时只给意图、何时加 `~`）在共享层 `permission::perm_display_with`，
    // 由 client-api 的单测钉住；这里只钉「合成出来的文本被原样画进 `perm` 段」。
    let mut info = base_info("http://127.0.0.1:8080");
    info.permission = Some("unrestricted→read".into());
    let text = status_text(&info, 200);
    assert!(text.contains("perm unrestricted→read"), "{text}");
}

/// 连接计数**不在状态栏里**：`连接 [n/8] ▲k` 长在左栏 lane 区的标题行
/// （`lane_list::lane_title`），同一条信息不再画两遍。这里钉住「状态栏上没有它」，
/// 免得将来又被顺手加回来 —— 两份读数迟早对不上，而且右下角不是「加一条连接」的落点。
#[test]
fn status_bar_has_no_lanes_segment() {
    let mut info = base_info("http://x");
    info.model = Some("gpt-x".into());
    info.context = "10k/100k (10%)".into();
    // 宽到足够放下所有段：不是挤掉的，是本来就不画。
    let text = status_text(&info, 200);
    assert!(!text.contains("lanes"), "lanes 段应只在左栏标题：{text}");
}

// ---- 窄屏工作区段（issue #425）----

/// 只在左右栏隐藏时给值：宽屏右栏标题已经写着同一个名字，状态栈行预算又正好用满。
#[test]
fn narrow_workspace_text_only_fires_when_sidebars_are_hidden() {
    assert_eq!(
        narrow_workspace_text(true, Some("/data/proj"), None, None),
        None,
        "宽屏不重复：标题里已经有了"
    );
    assert_eq!(
        narrow_workspace_text(false, Some("/data/proj"), None, None).as_deref(),
        Some("proj"),
        "取 basename，不把绝对路径塞进底栏"
    );
    // 尾斜杠与首尾空白：与右栏标题共用 `workspace_basename` + trim 的口径。
    assert_eq!(
        narrow_workspace_text(false, Some("  /data/proj/  "), None, None).as_deref(),
        Some("proj")
    );
}

/// 未设置工作区时窄屏**不是空白**：宽屏右栏有显式 not-set，窄屏不能反而更差。
#[test]
fn narrow_workspace_text_says_unset_instead_of_blank() {
    for path in [None, Some(""), Some("   ")] {
        assert_eq!(
            narrow_workspace_text(false, path, None, None).as_deref(),
            Some(WS_UNSET_TEXT),
            "空值要画成「未设置」，不是一片空白（那读起来像程序不知道）"
        );
    }
}

/// 超长目录名先截自己：别拿 `perm` 的列去换一个目录名。
#[test]
fn narrow_workspace_text_truncates_long_names() {
    let long = format!("/data/{}", "a".repeat(60));
    let text = narrow_workspace_text(false, Some(&long), None, None).expect("窄屏有值");
    assert!(
        unicode_width::UnicodeWidthStr::width(text.as_str()) <= WS_MAX_W,
        "截到 {WS_MAX_W} 列以内，实际 {text}"
    );
}

/// 段真的画出来了：非宽屏时状态行含 `ws <名字>`。
#[test]
fn status_line_shows_the_workspace_segment_on_narrow_screens() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.workspace = narrow_workspace_text(false, Some("/data/proj"), None, None);
    let text = status_text(&info, 200);
    assert!(text.contains("ws proj"), "{text}");
}

/// `workspace: None`（宽屏）时这一段根本不出现。
#[test]
fn status_line_hides_the_workspace_segment_on_wide_screens() {
    let info = base_info("http://127.0.0.1:8080");
    let text = status_text(&info, 200);
    assert!(!text.contains("ws "), "宽屏不该冒出 ws 段：{text}");
}

/// 条件段的代价：窄屏比宽屏**多且只多一段**（其余段一个不多、一个不少）。
///
/// 这条是「段恒在」那个决定的可执行版本：`view` 段靠恒在让纵版行数与鼠标命中共用同一份
/// `visible_segments`，而 `ws` 段只在窄屏存在 —— 能这么做的前提是窄屏不画状态栈。
#[test]
fn the_workspace_segment_is_the_only_extra_one_on_narrow_screens() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.permission = Some("read".into());
    let wide = environment_segments(&info, 200);
    info.workspace = narrow_workspace_text(false, Some("/p"), None, None);
    let narrow = environment_segments(&info, 200);
    assert_eq!(narrow.len(), wide.len() + 1, "窄屏多且只多一段");
    assert_eq!(
        narrow.first().map(|s| s.label),
        wide.first().map(|s| s.label),
        "首段仍是 `view`（与 Desktop 同序）"
    );
}

/// 80 列（最常见的窄终端）下 `ws` 与 `perm` 共存 —— issue #425 的主要目标宽度。
///
/// `perm` 提到 `serve` 同档（见 `priority::PERM`）之后，它的出现宽度从 100 前移到 80，
/// 代价是 `model` / `ctx` 顺延 —— 这两项在窄屏里本来也排不上号。
#[test]
fn at_eighty_columns_workspace_and_perm_both_fit() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.permission = Some("approved".into());
    info.workspace = narrow_workspace_text(false, Some("/data/crabmate-client"), None, None);
    let text = status_text(&info, 80);
    assert!(text.contains("ws crabmate-clie"), "{text}");
    assert!(text.contains("perm approved"), "{text}");
}

/// 60 列是物理下限：`serve` + `ws` 就吃掉预算，`perm` 进不来。
///
/// 这条**故意**把取舍钉死，而不是让它默默发生：50 列左右的预算里换任何一段进来都要挤掉
/// 另一段，此处取 `ws`（窄屏下它是工作区名的唯一来源，而权限档位在宽屏状态栈、
/// `/permission` 与审批弹窗里都还有出路）。80 列起两者共存，是上面那条测的。
#[test]
fn at_sixty_columns_the_budget_cannot_hold_both() {
    let mut info = base_info("http://127.0.0.1:8080");
    info.permission = Some("approved".into());
    info.workspace = narrow_workspace_text(false, Some("/data/crabmate-client"), None, None);
    let text = status_text(&info, 60);
    assert!(
        text.contains("ws crabmate-clie"),
        "60 列 `ws` 仍要可见：{text}"
    );
    assert!(
        !text.contains("perm approved"),
        "60 列放不下 `perm`（已知下限，取舍见 `priority::PERM`）：{text}"
    );
}

// ---- git 括注（issue #324）----

/// 分支以括注跟在仓库名后：`client(main)`，脏时 `client(main ●3)`。
#[test]
fn workspace_with_git_appends_the_branch_in_parentheses() {
    assert_eq!(
        workspace_with_git("client", Some("main"), None),
        "client(main)"
    );
    assert_eq!(
        workspace_with_git("client", Some("main"), Some("●3")),
        "client(main ●3)"
    );
    // detached 与三态短词走同一形态（值本身由 `head_label` / worker 给）。
    assert_eq!(
        workspace_with_git("client", Some("HEAD@1a2b3c4"), None),
        "client(HEAD@1a2b3c4)"
    );
    assert_eq!(
        workspace_with_git("client", Some("非 git"), None),
        "client(非 git)"
    );
}

/// 没有分支（老 serve / 拉取失败）时不括注 —— 一对空括号比没有更糟。
#[test]
fn workspace_with_git_omits_empty_suffix() {
    assert_eq!(workspace_with_git("client", None, None), "client");
    // 空白分支名同样视为没有。
    assert_eq!(
        workspace_with_git("client", Some("  "), Some("●3")),
        "client"
    );
    // 脏计数单独存在也不括注：分支是括号的锚点。
    assert_eq!(workspace_with_git("client", None, Some("●3")), "client");
}

/// 窄屏段连括注一起截在 `WS_MAX_W` 内。
#[test]
fn narrow_workspace_text_fits_the_git_suffix() {
    let text = narrow_workspace_text(false, Some("/data/client"), Some("main"), Some("●3"))
        .expect("窄屏有值");
    assert_eq!(text, "client(main ●3)");
}
