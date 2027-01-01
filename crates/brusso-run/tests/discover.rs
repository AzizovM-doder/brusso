//! Finding collections, workspaces and what Bruno has open.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use brusso_run::collection::{self, Collection};
use brusso_run::discover;

fn temp(name: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("brusso-discover-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&folder);
    fs::create_dir_all(&folder).unwrap();
    folder.canonicalize().unwrap()
}

fn file(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn bru_collection(root: &Path, name: &str) {
    file(
        root,
        "bruno.json",
        &format!(r#"{{"version":"1","name":"{name}","type":"collection"}}"#),
    );
    file(
        root,
        "environments/dev.bru",
        "vars {\n  host: http://a.test\n}\n",
    );
}

fn yml_collection(root: &Path, name: &str) {
    file(
        root,
        "opencollection.yml",
        &format!("opencollection: 1.0.0\ninfo:\n  name: {name}\n"),
    );
    file(
        root,
        "environments/prod.yml",
        "name: prod\nvariables:\n  - name: host\n    value: http://b.test\n",
    );
}

fn names(collection: &Collection) -> Vec<String> {
    collection
        .rows(&HashSet::new())
        .into_iter()
        .map(|row| row.name)
        .collect()
}

#[test]
fn a_parent_folder_gives_the_collections_inside_it() {
    let root = temp("parent");
    bru_collection(&root.join("api/shop"), "Shop");
    yml_collection(&root.join("api/users"), "Users");
    file(&root, "src/main.rs", "fn main() {}\n");

    let found = discover::find(&root);
    assert_eq!(
        found.collections,
        [root.join("api/shop"), root.join("api/users")]
    );
    let users = Collection::open(&found.collections[1]).unwrap();
    assert_eq!(users.environments[0].name, "prod");
}

#[test]
fn a_folder_inside_a_collection_gives_that_collection() {
    let root = temp("inside");
    bru_collection(&root, "Shop");
    fs::create_dir_all(root.join("orders")).unwrap();
    assert_eq!(discover::find(&root.join("orders")).collections, [root]);
}

#[test]
fn a_workspace_gives_its_collections_and_global_environments() {
    let root = temp("workspace");
    let outside = temp("workspace-outside");
    bru_collection(&root.join("collections/shop"), "Shop");
    yml_collection(&outside, "Users");
    file(
        &root,
        "workspace.yml",
        &format!(
            "opencollection: 1.0.0\ninfo:\n  name: Work\n  type: workspace\ncollections:\n  - name: Shop\n    path: collections/shop\n  - name: Users\n    path: {}\n  - name: Gone\n    path: collections/gone\n",
            outside.display()
        ),
    );
    file(
        &root,
        "environments/staging.yml",
        "name: staging\nvariables:\n  - name: token\n    value: abc\n",
    );

    let found = discover::find(&root);
    assert_eq!(found.workspaces, std::slice::from_ref(&root));
    assert_eq!(
        found.collections,
        [root.join("collections/shop"), outside.clone()]
    );
    assert_eq!(
        discover::workspace_of(&outside, &found.workspaces, None),
        Some(root.clone())
    );
    let environments = collection::workspace_environments(&root);
    assert_eq!(environments[0].name, "staging");
    assert_eq!(environments[0].environment.variables[0].value, "abc");
}

#[test]
fn what_bruno_has_open_is_read_from_its_preferences() {
    let data = temp("bruno-data");
    let listed = temp("bruno-listed");
    bru_collection(&listed, "Listed");
    let workspace = data.join("default-workspace");
    yml_collection(&workspace.join("collections/main"), "Main");
    file(
        &workspace,
        "workspace.yml",
        "info:\n  name: My Workspace\ncollections:\n  - name: Main\n    path: collections/main\n",
    );
    file(
        &data,
        "preferences.json",
        &serde_json::json!({ "lastOpenedCollections": [listed, data.join("gone")] }).to_string(),
    );

    let bruno = discover::bruno(&[data.join("absent"), data.clone()]);
    assert_eq!(bruno.default_workspace, Some(workspace.clone()));
    assert_eq!(
        bruno.found.collections,
        [workspace.join("collections/main"), listed]
    );
}

#[test]
fn the_tree_shows_every_folder_bruno_shows() {
    let root = temp("tree");
    let shared = temp("tree-shared");
    file(
        &root,
        "bruno.json",
        r#"{"version":"1","name":"T","type":"collection","ignore":["node_modules",".git","build"]}"#,
    );
    file(&shared, "ping.bru", "get {\n  url: http://a.test\n}\n");
    for folder in [
        ".hidden",
        "b",
        "a",
        "c",
        "build",
        "node_modules",
        "x/environments",
    ] {
        fs::create_dir_all(root.join(folder)).unwrap();
    }
    // `c` asks to be first; the others stay by name around it.
    file(&root, "c/folder.bru", "meta {\n  name: c\n  seq: 1\n}\n");
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&shared, root.join("linked")).unwrap();
        std::os::unix::fs::symlink(&root, root.join("a/loop")).unwrap();
    }

    let collection = Collection::open(&root).unwrap();
    let mut expected = vec!["c", ".hidden", "a", "b"];
    if cfg!(unix) {
        expected.extend(["linked", "ping"]);
    }
    expected.extend(["x", "environments"]);
    assert_eq!(names(&collection), expected);
}
