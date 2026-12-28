use std::sync::Arc;

use warp_util::standardized_path::StandardizedPath;

use crate::entry::{DirectoryEntry, Entry, FileId, FileMetadata};
use crate::file_tree_store::{FileTreeEntry, FileTreeEntryState};

fn std_path(s: &str) -> StandardizedPath {
    StandardizedPath::try_new(s).expect("test path should be valid")
}

fn create_file_entry(path: &str) -> Entry {
    let sp = std_path(path);
    Entry::File(FileMetadata {
        path: sp.clone(),
        file_id: FileId::new(),
        extension: sp.extension().map(|s| s.to_owned()),
        ignored: false,
    })
}

fn create_dir_entry(path: &str) -> Entry {
    Entry::Directory(DirectoryEntry {
        path: std_path(path),
        children: vec![],
        ignored: false,
        loaded: true,
    })
}

#[test]
fn test_remove_file() {
    let root = std_path("/repo");
    let mut tree = FileTreeEntry::new_for_directory(Arc::new(root.clone()));

    let file = std_path("/repo/file.txt");
    let file_entry = create_file_entry("/repo/file.txt");

    tree.insert_entry_at_path(Arc::new(file.clone()), file_entry);

    assert!(tree.get(&file).is_some());

    tree.remove(&file);

    assert!(tree.get(&file).is_none());
}

#[test]
fn test_remove_directory_with_children() {
    let root = std_path("/repo");
    let mut tree = FileTreeEntry::new_for_directory(Arc::new(root));

    let dir = std_path("/repo/src");
    let file = std_path("/repo/src/main.rs");

    tree.insert_entry_at_path(Arc::new(dir.clone()), create_dir_entry("/repo/src"));
    tree.insert_entry_at_path(
        Arc::new(file.clone()),
        create_file_entry("/repo/src/main.rs"),
    );

    assert!(tree.get(&dir).is_some());
    assert!(tree.get(&file).is_some());

    tree.remove(&dir);

    assert!(tree.get(&dir).is_none());
    assert!(tree.get(&file).is_none());
}

#[test]
fn test_rename_file() {
    let root = std_path("/repo");
    let mut tree = FileTreeEntry::new_for_directory(Arc::new(root));

    let old = std_path("/repo/old.txt");
    let new = std_path("/repo/new.txt");

    tree.insert_entry_at_path(Arc::new(old.clone()), create_file_entry("/repo/old.txt"));

    assert!(tree.get(&old).is_some());

    tree.rename_path(&old, &new);

    assert!(tree.get(&old).is_none());

    let new_entry = tree.get(&new);
    assert!(new_entry.is_some());
    if let Some(FileTreeEntryState::File(f)) = new_entry {
        assert_eq!(f.path.as_str(), "/repo/new.txt");
    } else {
        panic!("Expected file entry");
    }
}

#[test]
fn test_rename_directory_recursive() {
    let root = std_path("/repo");
    let mut tree = FileTreeEntry::new_for_directory(Arc::new(root));

    let old_dir = std_path("/repo/old_src");
    let new_dir = std_path("/repo/new_src");
    let child = std_path("/repo/old_src/main.rs");
    let new_child = std_path("/repo/new_src/main.rs");

    tree.insert_entry_at_path(Arc::new(old_dir.clone()), create_dir_entry("/repo/old_src"));
    tree.insert_entry_at_path(
        Arc::new(child.clone()),
        create_file_entry("/repo/old_src/main.rs"),
    );

    assert!(tree.get(&old_dir).is_some());
    assert!(tree.get(&child).is_some());

    let result = tree.rename_path(&old_dir, &new_dir);
    assert!(result, "Rename should succeed");

    assert!(tree.get(&old_dir).is_none(), "Old directory should be gone");
    assert!(tree.get(&child).is_none(), "Old child should be gone");

    let new_dir_entry = tree.get(&new_dir);
    assert!(new_dir_entry.is_some(), "New directory should exist");
    if let Some(FileTreeEntryState::Directory(d)) = new_dir_entry {
        assert_eq!(d.path.as_str(), "/repo/new_src");
    } else {
        panic!("Expected directory entry");
    }

    let new_child_entry = tree.get(&new_child);
    assert!(new_child_entry.is_some(), "New child should exist");
    if let Some(FileTreeEntryState::File(f)) = new_child_entry {
        assert_eq!(f.path.as_str(), "/repo/new_src/main.rs");
    } else {
        panic!("Expected file entry");
    }
}

#[test]
fn test_remove_nested_children_recursively() {
    let root = std_path("/repo");
    let mut tree = FileTreeEntry::new_for_directory(Arc::new(root));

    let foo = std_path("/repo/foo");
    let bar = std_path("/repo/foo/bar");
    let bazz = std_path("/repo/foo/bar/bazz");
    let buzz = std_path("/repo/foo/bar/bazz/buzz.rs");

    tree.insert_entry_at_path(Arc::new(foo.clone()), create_dir_entry("/repo/foo"));
    tree.insert_entry_at_path(Arc::new(bar.clone()), create_dir_entry("/repo/foo/bar"));
    tree.insert_entry_at_path(
        Arc::new(bazz.clone()),
        create_dir_entry("/repo/foo/bar/bazz"),
    );
    tree.insert_entry_at_path(
        Arc::new(buzz.clone()),
        create_file_entry("/repo/foo/bar/bazz/buzz.rs"),
    );

    assert!(tree.get(&foo).is_some());
    assert!(tree.get(&bar).is_some());
    assert!(tree.get(&bazz).is_some());
    assert!(tree.get(&buzz).is_some());

    tree.remove(&foo);

    assert!(tree.get(&foo).is_none(), "foo should be gone");
    assert!(tree.get(&bar).is_none(), "bar should be gone");
    assert!(tree.get(&bazz).is_none(), "bazz should be gone");
    assert!(tree.get(&buzz).is_none(), "buzz.rs should be gone");
}

#[test]
fn test_rename_directory_parent_child_link_consistency() {
    let root = std_path("/repo");
    let mut tree = FileTreeEntry::new_for_directory(Arc::new(root));

    let old_dir = std_path("/repo/old_src");
    let new_dir = std_path("/repo/new_src");
    let child = std_path("/repo/old_src/main.rs");

    tree.insert_entry_at_path(Arc::new(old_dir.clone()), create_dir_entry("/repo/old_src"));
    tree.insert_entry_at_path(
        Arc::new(child.clone()),
        create_file_entry("/repo/old_src/main.rs"),
    );

    let result = tree.rename_path(&old_dir, &new_dir);
    assert!(result, "Rename should succeed");

    let children: Vec<_> = tree.child_paths(&new_dir).collect();
    let new_child = std_path("/repo/new_src/main.rs");

    assert_eq!(children.len(), 1, "New directory should have 1 child");
    assert_eq!(
        children[0].as_str(),
        new_child.as_str(),
        "Child path in parent_to_child_map should match the renamed child path"
    );
}

/// Every open tab holds a copy of the tree. A file event must not copy the whole tree on the UI
/// thread because of them: only the file's piece and the piece with its directory's child list.
#[test]
fn test_a_write_beside_an_open_copy_copies_only_the_pieces_it_touches() {
    let root = std_path("/repo");
    let mut tree = FileTreeEntry::new_for_directory(Arc::new(root.clone()));
    for i in 0..5_000 {
        let path = format!("/repo/file{i}.txt");
        tree.insert_entry_at_path(Arc::new(std_path(&path)), create_file_entry(&path));
    }

    let seen_by_a_tab = tree.clone();
    let file = std_path("/repo/new.txt");
    tree.insert_entry_at_path(Arc::new(file.clone()), create_file_entry("/repo/new.txt"));
    assert!(tree.state_map.pieces_apart(&seen_by_a_tab.state_map) <= 2);

    let gone = std_path("/repo/file7.txt");
    tree.remove(&gone);
    assert!(tree.state_map.pieces_apart(&seen_by_a_tab.state_map) <= 3);

    // A path that is not there copies nothing.
    let before = tree.clone();
    tree.remove(&std_path("/repo/never/was.txt"));
    assert!(tree.get_mut(&std_path("/repo/never/was.txt")).is_none());
    assert_eq!(tree.state_map.pieces_apart(&before.state_map), 0);

    assert!(tree.get(&file).is_some() && tree.get(&gone).is_none());
    assert!(seen_by_a_tab.get(&file).is_none() && seen_by_a_tab.get(&gone).is_some());
    assert_eq!(tree.child_paths(&root).count(), 5_000);
    assert_eq!(seen_by_a_tab.child_paths(&root).count(), 5_000);
}
