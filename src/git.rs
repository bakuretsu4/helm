//! The checked-out branch of a project, read from `.git/HEAD` without running git.

use std::path::{Path, PathBuf};

/// Branch name (or a short commit id when detached) for the repository containing `dir`.
pub fn branch(dir: &Path) -> Option<String> {
    let git = dir.ancestors().map(|d| d.join(".git")).find(|g| g.exists())?;
    let git_dir = if git.is_file() {
        // A worktree or submodule: `gitdir: <path>`.
        let text = std::fs::read_to_string(&git).ok()?;
        let target = PathBuf::from(text.strip_prefix("gitdir:")?.trim());
        if target.is_absolute() { target } else { git.parent()?.join(target) }
    } else {
        git
    };
    let head = std::fs::read_to_string(git_dir.join("HEAD")).ok()?;
    let head = head.trim();
    match head.strip_prefix("ref: refs/heads/") {
        Some(name) => Some(name.to_owned()),
        None => Some(head.chars().take(7).collect()).filter(|s: &String| !s.is_empty()),
    }
}

#[cfg(test)]
mod tests {
    use super::branch;

    #[test]
    fn reads_branch_detached_head_and_worktree_pointers() {
        let root = std::env::temp_dir().join(format!("omp-ui-git-test-{}", std::process::id()));
        let repo = root.join("repo/sub");
        std::fs::create_dir_all(&repo).unwrap();
        std::fs::create_dir_all(root.join("repo/.git")).unwrap();
        std::fs::write(root.join("repo/.git/HEAD"), "ref: refs/heads/feature/x\n").unwrap();
        assert_eq!(branch(&repo).as_deref(), Some("feature/x"), "found from a subdirectory");

        std::fs::write(root.join("repo/.git/HEAD"), "0123456789abcdef\n").unwrap();
        assert_eq!(branch(&repo).as_deref(), Some("0123456"));

        let wt = root.join("wt");
        std::fs::create_dir_all(root.join("gitdirs/wt")).unwrap();
        std::fs::create_dir_all(&wt).unwrap();
        std::fs::write(wt.join(".git"), format!("gitdir: {}\n", root.join("gitdirs/wt").display())).unwrap();
        std::fs::write(root.join("gitdirs/wt/HEAD"), "ref: refs/heads/main\n").unwrap();
        assert_eq!(branch(&wt).as_deref(), Some("main"));

        assert_eq!(branch(&root.join("nowhere")), None);
        std::fs::remove_dir_all(&root).ok();
    }
}
