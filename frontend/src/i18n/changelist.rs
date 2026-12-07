use super::Locale;

// --- 变更集模态 ---

pub fn changelist_title(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "会话工作区变更",
        Locale::En => "Workspace changes (session)",
    }
}

pub fn changelist_refresh(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "刷新",
        Locale::En => "Refresh",
    }
}

pub fn changelist_loading(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "加载中…",
        Locale::En => "Loading…",
    }
}

pub fn changelist_rev(l: Locale, n: u64) -> String {
    match l {
        Locale::ZhHans => format!("rev {n}"),
        Locale::En => format!("rev {n}"),
    }
}

// --- 变更集文件列表（#320）：按变更类型分区 ---

/// 分区的先后由视图层的固定顺序决定，与正文里的出现顺序无关。
pub fn changelist_group_added(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "新增",
        Locale::En => "Added",
    }
}

pub fn changelist_group_modified(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "修改",
        Locale::En => "Modified",
    }
}

pub fn changelist_group_deleted(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "删除",
        Locale::En => "Deleted",
    }
}

/// 清单里有、但正文的差异块被截断，类型无法判定 —— 不要读成「修改」。
pub fn changelist_group_unmarked(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "未标注",
        Locale::En => "Unmarked",
    }
}

/// 可点路径按钮的悬停说明。
pub fn changelist_open_in_editor(l: Locale) -> &'static str {
    match l {
        Locale::ZhHans => "在编辑器中打开",
        Locale::En => "Open in editor",
    }
}

/// 可点路径按钮的无障碍标签（带路径，屏幕阅读器才分得清一行行）。
pub fn changelist_open_in_editor_path(l: Locale, path: &str) -> String {
    match l {
        Locale::ZhHans => format!("在编辑器中打开 {path}"),
        Locale::En => format!("Open {path} in editor"),
    }
}
