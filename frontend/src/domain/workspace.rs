//! 工作区目录树的纯规则（#606：照 `session` 的形状复制的第二个域）。
//!
//! 只吃普通数据类型（`HashSet` / `HashMap`），不碰信号 / DOM / IO，因此可在
//! host target `cargo test` —— `make test-frontend` 跑的就是 `cargo test --lib`。
//!
//! # 为什么这些规则在这里而不在 `crabmate-client-api`
//!
//! `workspace_rel` 的模块文档已经定过口径：父 + 子名拼装、父目录推导是两端逐字
//! 等价的纯函数，进共享层；而**展开集与子树裁剪属于各端 UI 结构**，由 `frontend`
//! 与 `crabmate-tui` 各写一份。所以本层只服务 `frontend`，不进共享层。
//!
//! # 边界（与 `session` 一致，勿破）
//!
//! 副作用留在调用侧；本层的纯度由 `scripts/check-domain-purity.sh` 机械校验。
//! 特别地：`prune_subtree` 对缓存值类型**泛型**——Web 侧的缓存值是
//! `crate::api::WorkspaceData`，而 `crate::api` 是域层禁用记号（HTTP / IO 属于
//! 接线侧），所以这里不能具名引用它。

use std::collections::{HashMap, HashSet};

use crabmate_client_api::workspace_rel::child_rel;

/// 将 `parent_rel` 的各级祖先（含自身）加入 `expanded`。
///
/// 空串与非首段产生的空片段一律跳过，于是 `"/a//b"` 与 `"a/b"` 同义 —— 与
/// `child_rel` 的拼装口径一致。已有的其它条目原样保留（幂等）。
pub fn expand_ancestor_dirs(expanded: &mut HashSet<String>, parent_rel: &str) {
    if parent_rel.is_empty() {
        return;
    }
    let mut acc = String::new();
    for part in parent_rel.split('/') {
        if part.is_empty() {
            continue;
        }
        acc = child_rel(acc.as_str(), part);
        expanded.insert(acc.clone());
    }
}

/// 删除 `deleted_rel` 后，把它及其子孙从展开集与目录缓存里移除。
///
/// 判前缀时先补 `/` 再比，所以删 `a/b` 不会误伤 `a/bc` —— 少了这个 `/`，
/// 删目录会连带清掉名字前缀相同的兄弟子树。
pub fn prune_subtree<V>(
    expanded: &mut HashSet<String>,
    cache: &mut HashMap<String, V>,
    deleted_rel: &str,
) {
    if deleted_rel.is_empty() {
        return;
    }
    let prefix = format!("{deleted_rel}/");
    expanded.retain(|p| p != deleted_rel && !p.starts_with(prefix.as_str()));
    cache.retain(|p, _| p != deleted_rel && !p.starts_with(prefix.as_str()));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(items: &[&str]) -> HashSet<String> {
        items.iter().map(|s| (*s).to_string()).collect()
    }

    fn sample_cache(items: &[&str]) -> HashMap<String, u32> {
        items
            .iter()
            .enumerate()
            .map(|(i, s)| ((*s).to_string(), i as u32))
            .collect()
    }

    #[test]
    fn expand_ignores_empty_parent() {
        let mut expanded = HashSet::new();
        expand_ancestor_dirs(&mut expanded, "");
        assert!(expanded.is_empty());
    }

    #[test]
    fn expand_adds_every_ancestor_including_self() {
        let mut expanded = HashSet::new();
        expand_ancestor_dirs(&mut expanded, "a/b/c");
        assert_eq!(expanded, set(&["a", "a/b", "a/b/c"]));
    }

    #[test]
    fn expand_skips_empty_slash_segments() {
        let mut expanded = HashSet::new();
        expand_ancestor_dirs(&mut expanded, "/a//b/");
        assert_eq!(expanded, set(&["a", "a/b"]));
    }

    #[test]
    fn expand_keeps_unrelated_entries() {
        let mut expanded = set(&["keep", "a"]);
        expand_ancestor_dirs(&mut expanded, "a/b");
        assert_eq!(expanded, set(&["keep", "a", "a/b"]));
    }

    #[test]
    fn prune_ignores_empty_target() {
        let mut expanded = set(&["a"]);
        let mut cache = sample_cache(&["a"]);
        prune_subtree(&mut expanded, &mut cache, "");
        assert_eq!(expanded, set(&["a"]));
        assert_eq!(cache.len(), 1);
    }

    #[test]
    fn prune_drops_target_and_descendants_from_both_containers() {
        let mut expanded = set(&["a", "a/b", "a/b/c", "keep"]);
        let mut cache = sample_cache(&["a", "a/b", "a/b/c", "keep"]);
        prune_subtree(&mut expanded, &mut cache, "a/b");
        assert_eq!(expanded, set(&["a", "keep"]));
        assert_eq!(
            cache.keys().cloned().collect::<HashSet<_>>(),
            set(&["a", "keep"])
        );
    }

    #[test]
    fn prune_keeps_sibling_sharing_the_name_prefix() {
        let mut expanded = set(&["a/b", "a/bc", "a/bc/d"]);
        let mut cache = sample_cache(&["a/b", "a/bc", "a/bc/d"]);
        prune_subtree(&mut expanded, &mut cache, "a/b");
        assert_eq!(expanded, set(&["a/bc", "a/bc/d"]));
        assert_eq!(cache.len(), 2);
    }

    #[test]
    fn prune_of_a_top_level_entry_keeps_its_siblings() {
        let mut expanded = set(&["a", "b"]);
        let mut cache = sample_cache(&["a", "b"]);
        prune_subtree(&mut expanded, &mut cache, "a");
        assert_eq!(expanded, set(&["b"]));
        assert_eq!(cache.keys().cloned().collect::<HashSet<_>>(), set(&["b"]));
    }

    /// 特征化测试（不是期望行为）：`deleted_rel` 带尾斜杠时前缀成了 `a/b//`，
    /// 于是**一个条目都删不掉**，被删子树的缓存会留下来。
    ///
    /// 这是搬运前的既有行为，本次只搬不改，所以先钉住。
    /// 调用侧 `app/workspace/fs_ops.rs::refresh_after_delete` 没有归一化尾斜杠，
    /// 而 `app/ide/tabs.rs` 的同类路径明确做了 `trim_end_matches('/')` —— 两处口径
    /// 不一致，属于独立缺陷，另行处理。
    #[test]
    fn prune_with_trailing_slash_deletes_nothing() {
        let mut expanded = set(&["a/b", "a/b/c"]);
        let mut cache = sample_cache(&["a/b", "a/b/c"]);
        prune_subtree(&mut expanded, &mut cache, "a/b/");
        assert_eq!(expanded, set(&["a/b", "a/b/c"]));
        assert_eq!(cache.len(), 2);
    }
}
