use std::path::PathBuf;

use repo_metadata::{RepositoryUpdate, TargetFile};

use super::skill_changes;

fn file(path: &str) -> TargetFile {
    TargetFile::new(PathBuf::from(path), false)
}

#[test]
fn only_paths_below_a_skills_directory_reach_the_skill_watcher() {
    let noise = RepositoryUpdate {
        added: [file("/home/me/.claude/projects/repo/session.jsonl")].into(),
        modified: [file("/home/me/.claude/history.jsonl")].into(),
        deleted: [file("/home/me/.claude/shell-snapshots/1.sh")].into(),
        moved: [(
            file("/home/me/.claude/runtime/a"),
            file("/home/me/.claude/runtime/a.tmp"),
        )]
        .into(),
        ..Default::default()
    };
    assert!(skill_changes(&noise).is_empty());

    let mut update = noise.clone();
    let skill = file("/home/me/.claude/skills/deploy/SKILL.md");
    let linked = file("/home/me/.claude/skills/linked");
    let gone = file("/home/me/.claude/skills/old");
    update.modified.insert(skill.clone());
    update.added.insert(linked.clone());
    update.deleted.insert(gone.clone());
    // A skill moved out of the skills directory is a skill that is gone.
    update
        .moved
        .insert(file("/home/me/.claude/trash/x"), file("/home/me/.claude/skills/x"));

    let kept = skill_changes(&update);
    assert_eq!(kept.modified, [skill].into());
    assert_eq!(kept.added, [linked].into());
    assert_eq!(kept.deleted, [gone].into());
    assert_eq!(kept.moved.len(), 1);
}
