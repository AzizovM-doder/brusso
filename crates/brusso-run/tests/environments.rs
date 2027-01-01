use brusso_run::collection::Collection;
use brusso_run::edit;

fn names(root: &std::path::Path) -> Vec<String> {
    Collection::open(root)
        .unwrap()
        .environments
        .iter()
        .map(|e| e.name.clone())
        .collect()
}

#[test]
fn environments_are_renamed_and_copied() {
    for yml in [false, true] {
        let root = std::env::temp_dir().join(format!("brusso-env-{}-{yml}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        if yml {
            std::fs::write(
                root.join("opencollection.yml"),
                "opencollection: 1.0.0\ninfo:\n  name: t\n",
            )
            .unwrap();
        } else {
            std::fs::write(root.join("bruno.json"), r#"{"version":"1","name":"t"}"#).unwrap();
        }
        edit::save_environment(&root, "base", &[], &[]).unwrap();
        edit::save_environment(&root, "child", &[], &[]).unwrap();
        edit::set_environment_parent(&root, "child", Some("base")).unwrap();

        assert_eq!(
            edit::rename_environment(&root, "base", "root").unwrap(),
            "root"
        );
        assert_eq!(names(&root), ["child", "root"]);
        let parent = Collection::open(&root).unwrap().environments[0]
            .extends
            .clone();
        assert_eq!(parent.as_deref(), Some("root"));
        assert!(edit::rename_environment(&root, "root", "child").is_err());

        assert_eq!(
            edit::duplicate_environment(&root, "root").unwrap(),
            "root copy"
        );
        assert_eq!(names(&root), ["child", "root", "root copy"]);
        if yml {
            let text = std::fs::read_to_string(edit::environment_file(&root, "root copy").unwrap())
                .unwrap();
            assert!(text.contains("name: \"root copy\""), "{text}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
