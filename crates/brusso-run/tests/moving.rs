use std::path::{Path, PathBuf};

use brusso_run::collection::{Collection, Item};
use brusso_run::edit::{self, Drop};

fn tree(items: &[Item]) -> String {
    items
        .iter()
        .map(|item| match item {
            Item::Folder(f) => format!("{}[{}]", f.name, tree(&f.items)),
            Item::Request(r) => r.name.clone(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn shown(root: &Path) -> String {
    tree(&Collection::open(root).unwrap().items)
}

fn fresh(tag: &str, yml: bool) -> PathBuf {
    let parent = std::env::temp_dir().join(format!("brusso-move-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&parent);
    std::fs::create_dir_all(&parent).unwrap();
    if yml {
        edit::new_collection(&parent, "api").unwrap()
    } else {
        let root = parent.join("api");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("bruno.json"), r#"{"version":"1","name":"t"}"#).unwrap();
        root
    }
}

#[test]
fn dragged_items_change_folder_and_order() {
    for yml in [false, true] {
        let root = fresh(if yml { "yml" } else { "bru" }, yml);
        let users = edit::new_folder(&root, "users").unwrap();
        let posts = edit::new_folder(&root, "posts").unwrap();
        let a = edit::new_request(&root, "a").unwrap();
        let b = edit::new_request(&root, "b").unwrap();
        let c = edit::new_request(&root, "c").unwrap();
        assert_eq!(shown(&root), "users[] posts[] a b c");

        edit::move_item(&root, &c, Drop::Before(&a)).unwrap();
        assert_eq!(shown(&root), "users[] posts[] c a b");
        edit::move_item(&root, &c, Drop::After(&b)).unwrap();
        assert_eq!(shown(&root), "users[] posts[] a b c");
        edit::move_item(&root, &posts, Drop::Before(&users)).unwrap();
        assert_eq!(shown(&root), "posts[] users[] a b c");

        let moved = edit::move_item(&root, &b, Drop::Into(&users)).unwrap();
        assert_eq!(shown(&root), "posts[] users[b] a c");
        edit::move_item(&root, &a, Drop::Before(&moved)).unwrap();
        assert_eq!(shown(&root), "posts[] users[a b] c");
        edit::move_item(&root, &users, Drop::Into(&posts)).unwrap();
        assert_eq!(shown(&root), "posts[users[a b]] c");

        // Refused, and nothing changes.
        assert!(edit::move_item(&root, &posts, Drop::Into(&posts.join("users"))).is_err());
        edit::new_request(&posts, "c").unwrap();
        assert!(edit::move_item(&root, &c, Drop::Into(&posts)).is_err());
        assert_eq!(shown(&root), "posts[users[a b] c] c");
        std::fs::remove_dir_all(root.parent().unwrap()).unwrap();
    }
}
