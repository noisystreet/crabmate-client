use super::Locale;

// --- 流式占位 / 非工具卡正文（工具卡 compact/detail 见 `crabmate_tool_card`）---

pub fn tool_card_prefix(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "工具：",
        Locale::En => "Tool: ",
    }
}

pub fn tool_card_fallback(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "工具输出",
        Locale::En => "Tool output",
    }
}

// --- 后台任务（run_command `async:true`）气泡 ---

/// 后台任务状态徽标可读文案（如「后台任务排队中」）。
pub fn tool_job_status_label(l: Locale, status: &str) -> String {
    let s = match status {
        "queued" => match l {
            Locale::ZhHans => "排队中",
            Locale::En => "queued",
        },
        "running" => match l {
            Locale::ZhHans => "运行中",
            Locale::En => "running",
        },
        "succeeded" => match l {
            Locale::ZhHans => "成功",
            Locale::En => "succeeded",
        },
        "failed" => match l {
            Locale::ZhHans => "失败",
            Locale::En => "failed",
        },
        "cancelled" => match l {
            Locale::ZhHans => "已取消",
            Locale::En => "cancelled",
        },
        "timed_out" => match l {
            Locale::ZhHans => "超时",
            Locale::En => "timed out",
        },
        other => other,
    };
    match l {
        Locale::ZhHans => format!("后台任务{s}"),
        Locale::En => format!("background job {s}"),
    }
}

/// 非终态后台任务的取消按钮文案。
pub fn tool_job_cancel_button(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "取消",
        Locale::En => "Cancel",
    }
}

/// 写盘工具卡「打开此文件」按钮文案（宽屏 IDE 布局可用）。
pub fn tool_open_file_button(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "打开此文件",
        Locale::En => "Open this file",
    }
}

/// 后台任务详情行（折叠展开后首行：任务 id 与状态）。
pub fn tool_job_detail_line(l: Locale, job_id: &str, status: &str) -> String {
    match l {
        Locale::ZhHans => format!("后台任务 {job_id}：{status}"),
        Locale::En => format!("background job {job_id}: {status}"),
    }
}

/// 实时输出区可读标签（无障碍 `role="log"`）。
pub fn tool_job_output_label(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "后台任务输出",
        Locale::En => "background job output",
    }
}

/// 实时输出因环形缓冲上限被丢弃早段的提示（`/output` 响应 `truncated=true`）。
pub fn tool_job_output_truncated_hint(l: Locale) -> String {
    match l {
        Locale::ZhHans => "输出过长已截断，仅保留最近一部分。".to_string(),
        Locale::En => "Output truncated; only the recent tail is kept.".to_string(),
    }
}

pub fn plan_generated(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "已生成分阶段规划。",
        Locale::En => "Staged plan generated.",
    }
}

pub fn plan_no_new_tool_calls_note(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "（本轮不调用新工具）",
        Locale::En => "(No new tool calls this turn)",
    }
}

pub fn plan_step_no_desc(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "(未提供描述)",
        Locale::En => "(no description)",
    }
}

pub fn plan_step_placeholder_id() -> &'static str {
    "step"
}

pub fn plan_step_line(l: Locale, idx: usize, id: &str, desc: &str) -> String {
    let n = idx + 1;
    match l {
        Locale::ZhHans => format!("{n}. `{id}`: {desc}"),
        Locale::En => format!("{n}. `{id}`: {desc}"),
    }
}
