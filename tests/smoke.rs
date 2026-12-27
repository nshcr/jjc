mod support;

use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::process::Command;
use std::process::Output;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;
use support::jj_available;

#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;

#[test]
fn edit_starts_at_requested_line_and_clamps_at_eof() -> io::Result<()> {
    let root = std::env::temp_dir().join(format!(
        "jjc-edit-line-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(&root)?;
    let file = root.join("with spaces.txt");
    let maximum_line = usize::MAX.to_string();
    for (original, line, expected) in [
        ("first\nsecond\n", "1", "Xfirst\nsecond\n"),
        ("first\nsecond\n", "2", "first\nXsecond\n"),
        ("first\nsecond\n", "999", "first\nXsecond\n"),
        ("first\r\n正文\r\nlast", "2", "first\r\nX正文\r\nlast"),
        ("", "1", "X"),
        ("", &maximum_line, "X"),
        ("first\nsecond\n", &maximum_line, "first\nXsecond\n"),
    ] {
        fs::write(&file, original)?;
        assert_success(
            Command::new(jjc())
                .args(["edit", "--line", line, "--"])
                .arg(&file)
                .env("JJC_KEYS", "iX<C-s>")
                .output()?,
        );
        assert_eq!(fs::read_to_string(&file)?, expected);
    }
    let output = Command::new(jjc())
        .args(["edit", "--line", "0"])
        .arg(&file)
        .env("JJC_KEYS", "iUNSAVED<C-s>")
        .output()?;
    assert!(!output.status.success());
    assert_eq!(fs::read_to_string(&file)?, "first\nXsecond\n");
    fs::remove_dir_all(root)?;
    Ok(())
}

#[test]
fn jj_bulk_describe_preserves_commit_headers_and_descriptions() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("bulk-describe")?;
    assert_success(
        jj(&repo)
            .args(["describe", "-m", "first description\n\nfirst body"])
            .output()?,
    );
    assert_success(
        jj(&repo)
            .args(["new", "-m", "second description\n\nsecond body"])
            .output()?,
    );
    // jj 0.46 places the first summary after six instruction/separator lines,
    // then separates these descriptions with seven lines including the body.
    assert_success(
        jj(&repo)
            .args(text_editor_config())
            .args(["describe", "--editor", "-r", "@ | @-"])
            .env(
                "JJC_KEYS",
                "ggjjjjjjccfirst edited<Esc>jjjjjjjccsecond edited<Esc><C-s>",
            )
            .output()?,
    );
    for (revision, expected) in [
        ("@-", "first edited\n\nfirst body\n"),
        ("@", "second edited\n\nsecond body\n"),
    ] {
        let output = jj(&repo)
            .args(["log", "-r", revision, "--no-graph", "-T", "description"])
            .output()?;
        assert_success_ref(&output);
        assert_eq!(output.stdout, expected.as_bytes());
    }
    fs::remove_dir_all(repo.parent().unwrap())?;
    Ok(())
}

#[test]
fn jj_bulk_describe_cancel_preserves_both_commits() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("bulk-describe-cancel")?;
    assert_success(
        jj(&repo)
            .args(["describe", "-m", "first description"])
            .output()?,
    );
    assert_success(
        jj(&repo)
            .args(["new", "-m", "second description"])
            .output()?,
    );
    let log_args = [
        "log",
        "-r",
        "@ | @-",
        "--no-graph",
        "-T",
        "commit_id ++ description",
    ];
    let before = jj(&repo).args(log_args).output()?;
    assert_success_ref(&before);
    let output = jj(&repo)
        .args(text_editor_config())
        .args(["describe", "--editor", "-r", "@ | @-"])
        .env("JJC_KEYS", "iUNSAVED<Esc>:q!<Enter>")
        .output()?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("edit canceled"));
    let after = jj(&repo).args(log_args).output()?;
    assert_success_ref(&after);
    assert_eq!(after.stdout, before.stdout);
    fs::remove_dir_all(repo.parent().unwrap())?;
    Ok(())
}

#[test]
fn jj_file_edit_updates_an_ancestor_and_rebases_the_working_copy() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("file-edit-ancestor")?;
    fs::write(repo.join("with spaces.txt"), "original\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "child"]).output()?);
    fs::write(repo.join("other.txt"), "child-only\n")?;
    assert_success(
        jj(&repo)
            .args(text_editor_config())
            .args(["file", "edit", "-r", "@-", "with spaces.txt"])
            .env("JJC_KEYS", "ccJJ: edited ancestor<C-s>")
            .output()?,
    );
    let output = jj(&repo)
        .args(["file", "show", "-r", "@-", "with spaces.txt"])
        .output()?;
    assert_success_ref(&output);
    assert_eq!(output.stdout, b"JJ: edited ancestor\n");
    assert_eq!(fs::read(repo.join("with spaces.txt"))?, output.stdout);
    assert_eq!(fs::read(repo.join("other.txt"))?, b"child-only\n");
    Ok(())
}

#[test]
fn jj_file_edit_creates_a_file_only_when_saved() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("file-edit-new")?;
    let before = jj(&repo)
        .args(["log", "-r", "@", "--no-graph", "-T", "commit_id"])
        .output()?;
    assert_success_ref(&before);
    let output = jj(&repo)
        .args(text_editor_config())
        .args(["file", "edit", "new file.txt"])
        .env("JJC_KEYS", "iUNSAVED<C-c>")
        .output()?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("edit canceled"));
    assert!(!repo.join("new file.txt").exists());
    let after = jj(&repo)
        .args(["log", "-r", "@", "--no-graph", "-T", "commit_id"])
        .output()?;
    assert_success_ref(&after);
    assert_eq!(before.stdout, after.stdout);

    assert_success(
        jj(&repo)
            .args(text_editor_config())
            .args(["file", "edit", "new file.txt"])
            .env("JJC_KEYS", "iCreated<C-s>")
            .output()?,
    );
    assert_eq!(fs::read(repo.join("new file.txt"))?, b"Created");
    // An ordinary file may be saved empty without description confirmation.
    assert_success(
        jj(&repo)
            .args(text_editor_config())
            .args(["file", "edit", "new file.txt"])
            .env("JJC_KEYS", "dd<C-s>")
            .output()?,
    );
    assert_eq!(fs::read(repo.join("new file.txt"))?, b"");
    Ok(())
}

#[test]
fn jj_describe_uses_jjc_editor() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("describe")?;
    let output = jj(&repo)
        .env("JJC_KEYS", "iSmoke<Esc>:wq<Enter>")
        .arg("--config")
        .arg(format!("ui.editor=[{},\"edit\"]", toml_string(jjc())))
        .arg("describe")
        .arg("--editor")
        .output()?;
    assert_success(output);

    let output = jj(&repo)
        .args(["log", "-r", "@", "--no-graph", "-T", "description"])
        .output()?;
    assert_success_ref(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "Smoke\n");
    Ok(())
}

#[test]
fn jj_describe_q_bang_cancels_edit() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("describe-cancel")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);

    let output = jj(&repo)
        .env("JJC_KEYS", "iChanged<Esc>:q!<Enter>")
        .arg("--config")
        .arg(format!("ui.editor=[{},\"edit\"]", toml_string(jjc())))
        .arg("describe")
        .arg("--editor")
        .output()?;
    assert!(!output.status.success());

    let output = jj(&repo)
        .args(["log", "-r", "@", "--no-graph", "-T", "description"])
        .output()?;
    assert_success_ref(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "base\n");
    Ok(())
}

#[test]
fn jj_describe_empty_message_warns_before_save() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("describe-empty-warning")?;

    let output = jj(&repo)
        .env("JJC_KEYS", ":wq<Enter>:q!<Enter>")
        .arg("--config")
        .arg(format!("ui.editor=[{},\"edit\"]", toml_string(jjc())))
        .arg("describe")
        .arg("--editor")
        .output()?;
    assert!(!output.status.success());

    let output = jj(&repo)
        .args(["log", "-r", "@", "--no-graph", "-T", "description"])
        .output()?;
    assert_success_ref(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    Ok(())
}

#[test]
fn jj_sparse_edit_can_save_an_empty_pattern_set() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("sparse-empty")?;

    let output = jj(&repo)
        .env("JJC_KEYS", "dd:wq<Enter>")
        .arg("--config")
        .arg(format!("ui.editor=[{},\"edit\"]", toml_string(jjc())))
        .args(["sparse", "edit"])
        .output()?;
    assert_success(output);

    let output = jj(&repo).args(["sparse", "list"]).output()?;
    assert_success_ref(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    Ok(())
}

#[test]
fn doctor_generated_config_reaches_edit_diff_and_merge_routes() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let edit_repo = init_repo("doctor-config-edit")?;
    let config_path = edit_repo
        .parent()
        .expect("test repository has a parent")
        .join("jjc.toml");
    let doctor = Command::new(jjc()).arg("doctor").output()?;
    assert_success_ref(&doctor);
    let doctor_text = String::from_utf8_lossy(&doctor.stdout);
    let (_, config) = doctor_text
        .split_once("recommended jj config:\n")
        .expect("doctor prints a recommended config block");
    toml::from_str::<toml::Value>(config).expect("doctor config is valid TOML");
    fs::write(&config_path, config)?;

    let output = jj(&edit_repo)
        .env("JJC_KEYS", "iDoctor config<Esc>:wq<Enter>")
        .arg("--config-file")
        .arg(&config_path)
        .args(["describe", "--editor"])
        .output()?;
    assert_success(output);
    let output = jj(&edit_repo)
        .args(["log", "-r", "@", "--no-graph", "-T", "description"])
        .output()?;
    assert_success_ref(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "Doctor config\n");

    let diff_repo = init_repo("doctor-config-diff")?;
    fs::write(diff_repo.join("file.txt"), "old\n")?;
    assert_success(jj(&diff_repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&diff_repo).args(["new", "-m", "work"]).output()?);
    fs::write(diff_repo.join("file.txt"), "new\n")?;
    let output = jj(&diff_repo)
        .env("JJC_KEYS", "w")
        .arg("--config-file")
        .arg(&config_path)
        .args(["split", "-m", "selected"])
        .output()?;
    assert_success(output);

    let merge_repo = conflict_repo("doctor-config-merge")?;
    let output = jj(&merge_repo)
        .env("JJC_KEYS", "3:wq<Enter>")
        .arg("--config-file")
        .arg(&config_path)
        .args(["resolve", "root:file.txt"])
        .output()?;
    assert_success(output);
    let output = jj(&merge_repo).args(["resolve", "--list"]).output()?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("No conflicts found"));
    Ok(())
}

#[test]
fn jj_restore_uses_jjc_diff_editor() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("restore")?;
    fs::write(repo.join("file.txt"), "a\nold\nc\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "work"]).output()?);
    fs::write(repo.join("file.txt"), "a\nnew\nc\n")?;

    let output = jj(&repo)
        .env("JJC_KEYS", "w")
        .args(diff_editor_config())
        .args(["restore", "-i", "--tool", "jjc"])
        .output()?;
    assert_success(output);

    assert_eq!(fs::read_to_string(repo.join("file.txt"))?, "a\nold\nc\n");
    Ok(())
}

#[test]
fn jj_restore_q_cancels_diff_editor() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("restore-cancel")?;
    fs::write(repo.join("file.txt"), "a\nold\nc\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "work"]).output()?);
    fs::write(repo.join("file.txt"), "a\nnew\nc\n")?;

    let output = jj(&repo)
        .env("JJC_KEYS", "q")
        .args(diff_editor_config())
        .args(["restore", "-i", "--tool", "jjc"])
        .output()?;
    assert!(!output.status.success());

    assert_eq!(fs::read_to_string(repo.join("file.txt"))?, "a\nnew\nc\n");
    Ok(())
}

#[test]
fn jj_split_uses_jjc_diff_editor() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("split")?;
    fs::write(repo.join("file.txt"), "a\nold1\nc\nold2\ne\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "work"]).output()?);
    fs::write(repo.join("file.txt"), "a\nnew1\nc\nnew2\ne\n")?;

    let output = jj(&repo)
        .env("JJC_KEYS", "w")
        .args(diff_editor_config())
        .args(["split", "--tool", "jjc", "-m", "selected"])
        .output()?;
    assert_success(output);

    let output = jj(&repo)
        .args(["log", "-r", "@-", "--no-graph", "-T", "description"])
        .output()?;
    assert_success_ref(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "selected\n");
    Ok(())
}

#[test]
fn jj_split_can_select_one_changed_line_with_jjc() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("line-split")?;
    fs::write(repo.join("file.txt"), "a\nold1\nc\nold2\ne\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "work"]).output()?);
    fs::write(repo.join("file.txt"), "a\nnew1\nc\nnew2\ne\n")?;

    let output = jj(&repo)
        .env("JJC_KEYS", "Ow")
        .args(diff_editor_config())
        .args(["split", "--tool", "jjc", "-m", "selected"])
        .output()?;
    assert_success(output);

    let output = jj(&repo)
        .args(["file", "show", "-r", "@-", "file.txt"])
        .output()?;
    assert_success_ref(&output);
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "a\nnew1\nc\nold2\ne\n"
    );
    Ok(())
}

#[test]
fn jj_split_can_select_deleted_line_with_jjc() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("deleted-line-split")?;
    fs::write(repo.join("file.txt"), "a\nold\nc\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "work"]).output()?);
    fs::write(repo.join("file.txt"), "a\nc\n")?;

    let output = jj(&repo)
        .env("JJC_KEYS", "w")
        .args(diff_editor_config())
        .args(["split", "--tool", "jjc", "-m", "selected"])
        .output()?;
    assert_success(output);

    let output = jj(&repo)
        .args(["file", "show", "-r", "@-", "file.txt"])
        .output()?;
    assert_success_ref(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a\nc\n");
    Ok(())
}

#[test]
fn jj_split_can_select_added_file_with_jjc() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("added-file-split")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "work"]).output()?);
    fs::write(repo.join("added.txt"), "new\n")?;

    let output = jj(&repo)
        .env("JJC_KEYS", "w")
        .args(diff_editor_config())
        .args(["split", "--tool", "jjc", "-m", "selected"])
        .output()?;
    assert_success(output);

    let output = jj(&repo)
        .args(["file", "show", "-r", "@-", "added.txt"])
        .output()?;
    assert_success_ref(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "new\n");
    Ok(())
}

#[test]
fn jj_split_can_keep_only_the_current_hunk_with_jjc() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("file-select-split")?;
    fs::write(repo.join("a.txt"), "old-a\n")?;
    fs::write(repo.join("b.txt"), "old-b\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "work"]).output()?);
    fs::write(repo.join("a.txt"), "new-a\n")?;
    fs::write(repo.join("b.txt"), "new-b\n")?;

    let output = jj(&repo)
        .env("JJC_KEYS", "ow")
        .args(diff_editor_config())
        .args(["split", "--tool", "jjc", "-m", "selected"])
        .output()?;
    assert_success(output);

    let output = jj(&repo)
        .args(["file", "show", "-r", "@-", "a.txt"])
        .output()?;
    assert_success_ref(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "new-a\n");
    let output = jj(&repo)
        .args(["file", "show", "-r", "@-", "b.txt"])
        .output()?;
    assert_success_ref(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "old-b\n");
    Ok(())
}

#[test]
fn jj_absorb_uses_jjc_diff_editor() -> io::Result<()> {
    check_absorb_selection("all", "w", true, true, true)
}

#[test]
fn jj_absorb_keeps_unselected_hunks_in_the_source() -> io::Result<()> {
    check_absorb_selection("partial", "ow", true, true, false)
}

#[test]
fn jj_absorb_can_leave_all_changes_in_the_source() -> io::Result<()> {
    check_absorb_selection("none", "dw", false, false, false)
}

#[test]
fn jj_absorb_cancel_preserves_both_revisions() -> io::Result<()> {
    check_absorb_selection("cancel", "dq", false, false, false)
}

fn check_absorb_selection(
    name: &str,
    keys: &str,
    succeeds: bool,
    first_selected: bool,
    second_selected: bool,
) -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo(&format!("absorb-{name}"))?;
    let content = |first, second| {
        format!(
            "first = {first}\ncommon-1\ncommon-2\ncommon-3\ncommon-4\n\
             common-5\ncommon-6\ncommon-7\ncommon-8\nsecond = {second}\n"
        )
    };
    fs::write(repo.join("file.txt"), content("old", "old"))?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "source"]).output()?);
    let source = content("new", "new");
    fs::write(repo.join("file.txt"), &source)?;
    let before = jj(&repo)
        .args([
            "log",
            "-r",
            "@ | @-",
            "--no-graph",
            "-T",
            "commit_id ++ '\n'",
        ])
        .output()?;
    assert_success_ref(&before);

    let mut command = jj(&repo);
    command.env("JJC_KEYS", keys).args(diff_editor_config());
    if name == "all" {
        command.args(["absorb", "-i"]);
    } else {
        // --tool implies --interactive in jj.
        command.args(["absorb", "--tool", "jjc"]);
    }
    let output = command.output()?;
    if succeeds {
        assert_success(output);
    } else {
        assert!(!output.status.success());
        if name == "none" {
            assert!(String::from_utf8_lossy(&output.stderr).contains("No changes selected"));
        } else {
            assert!(String::from_utf8_lossy(&output.stderr).contains("canceled"));
        }
    }

    let parent = jj(&repo)
        .args(["file", "show", "-r", "@-", "file.txt"])
        .output()?;
    assert_success_ref(&parent);
    assert_eq!(
        parent.stdout,
        content(
            if first_selected { "new" } else { "old" },
            if second_selected { "new" } else { "old" },
        )
        .as_bytes()
    );
    let remaining = jj(&repo)
        .args(["file", "show", "-r", "@", "file.txt"])
        .output()?;
    assert_success_ref(&remaining);
    assert_eq!(remaining.stdout, source.as_bytes());
    assert_eq!(fs::read(repo.join("file.txt"))?, source.as_bytes());

    if !first_selected && !second_selected {
        let after = jj(&repo)
            .args([
                "log",
                "-r",
                "@ | @-",
                "--no-graph",
                "-T",
                "commit_id ++ '\n'",
            ])
            .output()?;
        assert_success_ref(&after);
        assert_eq!(
            after.stdout, before.stdout,
            "no selection must not rewrite commits"
        );
    }
    fs::remove_dir_all(repo.parent().expect("test repository has a parent"))?;
    Ok(())
}

#[test]
fn jj_restore_can_restore_deleted_file_with_jjc() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("deleted-file-restore")?;
    fs::write(repo.join("file.txt"), "old\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "work"]).output()?);
    fs::remove_file(repo.join("file.txt"))?;

    let output = jj(&repo)
        .env("JJC_KEYS", "w")
        .args(diff_editor_config())
        .args(["restore", "-i", "--tool", "jjc"])
        .output()?;
    assert_success(output);

    assert_eq!(fs::read_to_string(repo.join("file.txt"))?, "old\n");
    Ok(())
}

#[test]
fn jj_restore_can_restore_binary_file_with_jjc() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("binary-file-restore")?;
    fs::write(repo.join("file.bin"), [0, 1])?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "work"]).output()?);
    fs::write(repo.join("file.bin"), [0xff, 2])?;

    let output = jj(&repo)
        .env("JJC_KEYS", "w")
        .args(diff_editor_config())
        .args(["restore", "-i", "--tool", "jjc"])
        .output()?;
    assert_success(output);

    assert_eq!(fs::read(repo.join("file.bin"))?, vec![0, 1]);
    Ok(())
}

#[test]
fn jj_resolve_uses_jjc_merge_editor() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("resolve")?;
    fs::write(repo.join("file.txt"), "base\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "left"]).output()?);
    fs::write(repo.join("file.txt"), "left\n")?;
    let left = rev(&repo)?;
    assert_success(jj(&repo).args(["new", "@-", "-m", "right"]).output()?);
    fs::write(repo.join("file.txt"), "right\n")?;
    let right = rev(&repo)?;
    assert_success(
        jj(&repo)
            .args(["new", &left, &right, "-m", "merge"])
            .output()?,
    );

    let output = jj(&repo)
        .env("JJC_KEYS", "3:wq<Enter>")
        .args(merge_editor_config())
        .args(["resolve", "--tool", "jjc", "file.txt"])
        .output()?;
    assert_success(output);

    assert_eq!(fs::read_to_string(repo.join("file.txt"))?, "right\n");
    let output = jj(&repo).args(["resolve", "--list"]).output()?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("No conflicts found"));
    Ok(())
}

#[test]
fn jj_resolve_without_path_invokes_jjc_for_each_conflict() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = multi_conflict_repo("resolve-multiple")?;

    let output = jj(&repo)
        .env("JJC_KEYS", "3:wq<Enter>")
        .args(merge_editor_config())
        .args(["resolve", "--tool", "jjc"])
        .output()?;
    assert_success(output);

    assert_eq!(fs::read_to_string(repo.join("a.txt"))?, "right-a\n");
    assert_eq!(fs::read_to_string(repo.join("b.txt"))?, "right-b\n");
    let output = jj(&repo).args(["resolve", "--list"]).output()?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("No conflicts found"));
    Ok(())
}

#[test]
fn jj_resolve_q_cancels_merge_editor() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = conflict_repo("resolve-cancel")?;

    let output = jj(&repo)
        .env("JJC_KEYS", "q")
        .args(merge_editor_config())
        .args(["resolve", "--tool", "jjc", "file.txt"])
        .output()?;
    assert!(!output.status.success());

    let output = jj(&repo).args(["resolve", "--list"]).output()?;
    assert_success_ref(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("file.txt"));
    assert!(!fs::read(repo.join("file.txt"))?.is_empty());
    Ok(())
}

#[test]
fn jj_resolve_uses_jjc_for_binary_conflict() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("binary-resolve")?;
    fs::write(repo.join("file.bin"), [0, 1, 2])?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "left"]).output()?);
    fs::write(repo.join("file.bin"), [0xff, 1])?;
    let left = rev(&repo)?;
    assert_success(jj(&repo).args(["new", "@-", "-m", "right"]).output()?);
    fs::write(repo.join("file.bin"), [0xfe, 2])?;
    let right = rev(&repo)?;
    assert_success(
        jj(&repo)
            .args(["new", &left, &right, "-m", "merge"])
            .output()?,
    );

    let output = jj(&repo)
        .env("JJC_KEYS", "1w")
        .args(merge_editor_config())
        .args(["resolve", "--tool", "jjc", "file.bin"])
        .output()?;
    assert_success(output);

    assert_eq!(fs::read(repo.join("file.bin"))?, vec![0xff, 1]);
    Ok(())
}

#[test]
fn jj_resolve_delete_modify_can_keep_modified_side() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = delete_modify_repo("delete-modify-keep")?;

    let output = jj(&repo)
        .env("JJC_KEYS", "3:wq<Enter>")
        .args(merge_editor_config())
        .args(["resolve", "--tool", "jjc", "file.txt"])
        .output()?;
    assert_success(output);

    assert_eq!(fs::read_to_string(repo.join("file.txt"))?, "right\n");
    Ok(())
}

#[test]
fn jj_resolve_rejects_confirmed_empty_file_side() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("resolve-empty-output")?;
    fs::write(repo.join("file.txt"), "base\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "empty-file"]).output()?);
    fs::write(repo.join("file.txt"), "")?;
    let left = rev(&repo)?;
    assert_success(jj(&repo).args(["new", "@-", "-m", "right"]).output()?);
    fs::write(repo.join("file.txt"), "right\n")?;
    let right = rev(&repo)?;
    assert_success(
        jj(&repo)
            .args(["new", &left, &right, "-m", "merge"])
            .output()?,
    );
    let original = fs::read(repo.join("file.txt"))?;

    let output = jj(&repo)
        .env("JJC_KEYS", "1<C-s><C-s>")
        .args(marker_merge_editor_config())
        .args(["resolve", "--tool", "jjc", "file.txt"])
        .output()?;
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("The output file is either unchanged or empty after the editor quit"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let output = jj(&repo).args(["resolve", "--list"]).output()?;
    assert_success_ref(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("file.txt"));
    assert_eq!(fs::read(repo.join("file.txt"))?, original);
    Ok(())
}

#[test]
fn jj_resolve_rejects_confirmed_delete_side_as_empty_output() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = delete_modify_repo("delete-modify-delete")?;
    let original = fs::read(repo.join("file.txt"))?;

    let output = jj(&repo)
        .env("JJC_KEYS", "1<C-s><C-s>")
        .args(marker_merge_editor_config())
        .args(["resolve", "--tool", "jjc", "file.txt"])
        .output()?;
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("The output file is either unchanged or empty after the editor quit"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let output = jj(&repo).args(["resolve", "--list"]).output()?;
    assert_success_ref(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("file.txt"));
    assert_eq!(fs::read(repo.join("file.txt"))?, original);
    Ok(())
}

#[cfg(unix)]
#[test]
fn jj_resolve_rejects_removing_the_tool_output_file() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = delete_modify_repo("delete-modify-missing-output")?;
    let original = fs::read(repo.join("file.txt"))?;

    // Probe the upstream protocol directly: even a successful tool cannot
    // express deletion by removing its temporary output path.
    let output = jj(&repo)
        .args([
            "--config",
            "merge-tools.remove-output.program=\"rm\"",
            "--config",
            "merge-tools.remove-output.merge-args=[\"$output\"]",
            "--config",
            "merge-tools.remove-output.merge-tool-edits-conflict-markers=true",
            "--config",
            "merge-tools.remove-output.conflict-marker-style=\"git\"",
            "resolve",
            "--tool",
            "remove-output",
            "file.txt",
        ])
        .output()?;
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("I/O error"), "{stderr}");
    assert!(stderr.contains("No such file or directory"), "{stderr}");

    let output = jj(&repo).args(["resolve", "--list"]).output()?;
    assert_success_ref(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("file.txt"));
    assert_eq!(fs::read(repo.join("file.txt"))?, original);
    Ok(())
}

#[cfg(unix)]
#[test]
fn jj_resolve_executable_bit_conflict_stays_protocol_limited() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("executable-bit")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "left"]).output()?);
    fs::write(repo.join("script.sh"), "#!/bin/sh\necho left\n")?;
    set_mode(&repo.join("script.sh"), 0o755)?;
    let left = rev(&repo)?;
    assert_success(jj(&repo).args(["new", "@-", "-m", "right"]).output()?);
    fs::write(repo.join("script.sh"), "#!/bin/sh\necho right\n")?;
    set_mode(&repo.join("script.sh"), 0o644)?;
    let right = rev(&repo)?;
    assert_success(
        jj(&repo)
            .args(["new", &left, &right, "-m", "merge"])
            .output()?,
    );

    let output = jj(&repo)
        .env("JJC_KEYS", "3w")
        .args(merge_editor_config())
        .args(["resolve", "--tool", "jjc", "script.sh"])
        .output()?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("executable bit"));

    let output = jj(&repo).args(["resolve", "--list"]).output()?;
    assert_success_ref(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("script.sh"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn jj_resolve_symlink_conflict_stays_protocol_limited() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("symlink")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "left"]).output()?);
    std::os::unix::fs::symlink("left-target", repo.join("link"))?;
    let left = rev(&repo)?;
    assert_success(jj(&repo).args(["new", "@-", "-m", "right"]).output()?);
    fs::write(repo.join("link"), "right\n")?;
    let right = rev(&repo)?;
    assert_success(
        jj(&repo)
            .args(["new", &left, &right, "-m", "merge"])
            .output()?,
    );

    let output = jj(&repo)
        .env("JJC_KEYS", "3w")
        .args(merge_editor_config())
        .args(["resolve", "--tool", "jjc", "link"])
        .output()?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("normal files"));

    let output = jj(&repo).args(["resolve", "--list"]).output()?;
    assert_success_ref(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("symlink"));
    Ok(())
}

#[test]
fn jj_resolve_file_directory_conflict_stays_protocol_limited() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = init_repo("file-directory")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "left"]).output()?);
    fs::write(repo.join("path"), "left\n")?;
    let left = rev(&repo)?;
    assert_success(jj(&repo).args(["new", "@-", "-m", "right"]).output()?);
    fs::create_dir(repo.join("path"))?;
    fs::write(repo.join("path").join("file.txt"), "right\n")?;
    let right = rev(&repo)?;
    assert_success(
        jj(&repo)
            .args(["new", &left, &right, "-m", "merge"])
            .output()?,
    );

    let output = jj(&repo)
        .env("JJC_KEYS", "3w")
        .args(merge_editor_config())
        .args(["resolve", "--tool", "jjc", "path"])
        .output()?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("normal files"));

    let output = jj(&repo).args(["resolve", "--list"]).output()?;
    assert_success_ref(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("directory"));
    Ok(())
}

#[test]
fn jj_resolve_handles_canceled_directory_and_file_terms() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    for (target, pivot) in [("d", "d/a"), ("d/a", "d")] {
        let repo = init_repo("canceled-terms")?;
        let write_side = |path: &str, content: &str| -> io::Result<()> {
            let file = repo.join(path);
            fs::create_dir_all(file.parent().unwrap())?;
            fs::write(file, content)?;
            fs::write(repo.join("other"), content)
        };
        let remove_side = |path: &str| -> io::Result<()> {
            fs::remove_file(repo.join(path))?;
            if repo.join("d").is_dir() {
                fs::remove_dir(repo.join("d"))?;
            }
            Ok(())
        };

        // At target the merge is left - pivot + middle - base + right.
        // The middle branch keeps pivot's entry. A separate three-way
        // conflict prevents jj from canceling whole trees at the root.
        write_side(target, "base\n")?;
        assert_success(jj(&repo).args(["new", "-m", "pivot"]).output()?);
        remove_side(target)?;
        write_side(pivot, "pivot\n")?;
        assert_success(jj(&repo).args(["new", "-m", "left"]).output()?);
        remove_side(pivot)?;
        write_side(target, "left\n")?;
        let left = rev(&repo)?;
        assert_success(jj(&repo).args(["new", "@-", "-m", "middle"]).output()?);
        fs::write(repo.join("other"), "middle\n")?;
        let middle = rev(&repo)?;
        assert_success(jj(&repo).args(["new", "@--", "-m", "right"]).output()?);
        write_side(target, "right\n")?;
        let right = rev(&repo)?;
        assert_success(jj(&repo).args(["new", &left, &middle, &right]).output()?);

        assert!(fs::read_to_string(repo.join(target))?.contains("<<<<<<<"));
        let other = fs::read(repo.join("other"))?;
        assert_success(
            jj(&repo)
                .env("JJC_KEYS", "3:wq<Enter>")
                .args(merge_editor_config())
                .args(["resolve", "--tool", "jjc", target])
                .output()?,
        );
        assert_eq!(fs::read_to_string(repo.join(target))?, "right\n");
        assert_eq!(fs::read(repo.join("other"))?, other);
        let output = jj(&repo).args(["resolve", "--list"]).output()?;
        assert_success_ref(&output);
        let remaining = String::from_utf8_lossy(&output.stdout);
        assert_eq!(remaining.lines().count(), 1, "{remaining}");
        assert!(
            remaining.starts_with("other") && remaining.contains("3-sided"),
            "{remaining}"
        );
    }
    Ok(())
}

#[test]
fn jj_resolve_multi_side_conflict_stays_protocol_limited() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = multi_side_conflict_repo("multi-side")?;

    let output = jj(&repo)
        .env("JJC_KEYS", "3w")
        .args(merge_editor_config())
        .args(["resolve", "--tool", "jjc", "file.txt"])
        .output()?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("3 sides"));

    let output = jj(&repo).args(["resolve", "--list"]).output()?;
    assert_success_ref(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("3-sided"));
    Ok(())
}

#[test]
fn jj_resolve_text_editor_resolves_three_sided_conflict() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = multi_side_conflict_repo("text-editor-three-sided")?;
    let original = fs::read_to_string(repo.join("file.txt"))?;
    let conflicts = jj(&repo).args(["resolve", "--list"]).output()?;
    assert_success_ref(&conflicts);
    assert!(String::from_utf8_lossy(&conflicts.stdout).contains("3-sided"));

    // Replace the materialized markers and all three sides in the ordinary
    // text editor; this route uses ui.editor, not merge-tools.jjc.
    let keys = format!(
        "gg{}iResolved all three sides<C-s>",
        "dd".repeat(original.lines().count())
    );
    assert_success(
        jj(&repo)
            .args(text_editor_config())
            .args(["resolve", "--tool", ":editor", "root:file.txt"])
            .env("JJC_KEYS", keys)
            .output()?,
    );
    assert_eq!(
        fs::read(repo.join("file.txt"))?,
        b"Resolved all three sides\n"
    );
    let output = jj(&repo).args(["resolve", "--list"]).output()?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("No conflicts found"));
    fs::remove_dir_all(repo.parent().unwrap())?;
    Ok(())
}

#[test]
fn jj_resolve_text_editor_cancel_preserves_three_sided_conflict() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = multi_side_conflict_repo("text-editor-three-sided-cancel")?;
    let original = fs::read(repo.join("file.txt"))?;
    let log_args = ["log", "-r", "@", "--no-graph", "-T", "commit_id"];
    let before = jj(&repo).args(log_args).output()?;
    assert_success_ref(&before);
    let output = jj(&repo)
        .args(text_editor_config())
        .args(["resolve", "--tool", ":editor", "root:file.txt"])
        .env("JJC_KEYS", "iUNSAVED<C-c>")
        .output()?;
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("edit canceled"));
    assert_eq!(fs::read(repo.join("file.txt"))?, original);
    let after = jj(&repo).args(log_args).output()?;
    assert_success_ref(&after);
    assert_eq!(after.stdout, before.stdout);
    let conflicts = jj(&repo).args(["resolve", "--list"]).output()?;
    assert_success_ref(&conflicts);
    assert!(String::from_utf8_lossy(&conflicts.stdout).contains("3-sided"));
    fs::remove_dir_all(repo.parent().unwrap())?;
    Ok(())
}

#[test]
fn jj_resolve_text_editor_rejects_unchanged_output() -> io::Result<()> {
    if !jj_available() {
        return Ok(());
    }
    let repo = multi_side_conflict_repo("text-editor-unchanged")?;
    let original = fs::read(repo.join("file.txt"))?;
    let log_args = ["log", "-r", "@", "--no-graph", "-T", "commit_id"];
    let before = jj(&repo).args(log_args).output()?;
    assert_success_ref(&before);
    let output = jj(&repo)
        .args(text_editor_config())
        .args(["resolve", "--tool", ":editor", "root:file.txt"])
        .env("JJC_KEYS", "<C-s>")
        .output()?;
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("The output file is either unchanged or empty after the editor quit"),
        "{stderr}"
    );
    assert_eq!(fs::read(repo.join("file.txt"))?, original);
    let after = jj(&repo).args(log_args).output()?;
    assert_success_ref(&after);
    assert_eq!(after.stdout, before.stdout);
    let conflicts = jj(&repo).args(["resolve", "--list"]).output()?;
    assert_success_ref(&conflicts);
    assert!(String::from_utf8_lossy(&conflicts.stdout).contains("3-sided"));
    fs::remove_dir_all(repo.parent().unwrap())?;
    Ok(())
}

fn multi_side_conflict_repo(name: &str) -> io::Result<PathBuf> {
    let repo = init_repo(name)?;
    fs::write(repo.join("file.txt"), "base\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    let one = change_file_on_new_child(&repo, "one", "one\n")?;
    let two = change_file_on_new_child(&repo, "two", "two\n")?;
    let three = change_file_on_new_child(&repo, "three", "three\n")?;
    assert_success(
        jj(&repo)
            .args(["new", &one, &two, &three, "-m", "merge"])
            .output()?,
    );
    Ok(repo)
}

fn init_repo(name: &str) -> io::Result<PathBuf> {
    let root = std::env::temp_dir().join(format!(
        "jjc-smoke-{name}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let repo = root.join("repo");
    fs::create_dir_all(&root)?;
    assert_success(
        Command::new("jj")
            .args(["git", "init"])
            .arg(&repo)
            .output()?,
    );
    Ok(repo)
}

fn delete_modify_repo(name: &str) -> io::Result<PathBuf> {
    let repo = init_repo(name)?;
    fs::write(repo.join("file.txt"), "base\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "left"]).output()?);
    fs::remove_file(repo.join("file.txt"))?;
    let left = rev(&repo)?;
    assert_success(jj(&repo).args(["new", "@-", "-m", "right"]).output()?);
    fs::write(repo.join("file.txt"), "right\n")?;
    let right = rev(&repo)?;
    assert_success(
        jj(&repo)
            .args(["new", &left, &right, "-m", "merge"])
            .output()?,
    );
    Ok(repo)
}

fn conflict_repo(name: &str) -> io::Result<PathBuf> {
    let repo = init_repo(name)?;
    fs::write(repo.join("file.txt"), "base\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "left"]).output()?);
    fs::write(repo.join("file.txt"), "left\n")?;
    let left = rev(&repo)?;
    assert_success(jj(&repo).args(["new", "@-", "-m", "right"]).output()?);
    fs::write(repo.join("file.txt"), "right\n")?;
    let right = rev(&repo)?;
    assert_success(
        jj(&repo)
            .args(["new", &left, &right, "-m", "merge"])
            .output()?,
    );
    Ok(repo)
}

fn multi_conflict_repo(name: &str) -> io::Result<PathBuf> {
    let repo = init_repo(name)?;
    fs::write(repo.join("a.txt"), "base-a\n")?;
    fs::write(repo.join("b.txt"), "base-b\n")?;
    assert_success(jj(&repo).args(["describe", "-m", "base"]).output()?);
    assert_success(jj(&repo).args(["new", "-m", "left"]).output()?);
    fs::write(repo.join("a.txt"), "left-a\n")?;
    fs::write(repo.join("b.txt"), "left-b\n")?;
    let left = rev(&repo)?;
    assert_success(jj(&repo).args(["new", "@-", "-m", "right"]).output()?);
    fs::write(repo.join("a.txt"), "right-a\n")?;
    fs::write(repo.join("b.txt"), "right-b\n")?;
    let right = rev(&repo)?;
    assert_success(
        jj(&repo)
            .args(["new", &left, &right, "-m", "merge"])
            .output()?,
    );
    Ok(repo)
}

fn change_file_on_new_child(repo: &Path, message: &str, content: &str) -> io::Result<String> {
    assert_success(jj(repo).args(["new", "@-", "-m", message]).output()?);
    fs::write(repo.join("file.txt"), content)?;
    rev(repo)
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) -> io::Result<()> {
    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(mode);
    fs::set_permissions(path, permissions)
}

fn jj(repo: &Path) -> Command {
    let mut command = Command::new("jj");
    command.current_dir(repo).arg("--no-pager");
    command
}

fn rev(repo: &Path) -> io::Result<String> {
    let output = jj(repo)
        .args(["log", "-r", "@", "--no-graph", "-T", "change_id.short()"])
        .output()?;
    assert_success_ref(&output);
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn diff_editor_config() -> Vec<String> {
    vec![
        "--config".into(),
        "ui.diff-editor=\"jjc\"".into(),
        "--config".into(),
        format!("merge-tools.jjc.program={}", toml_string(jjc())),
        "--config".into(),
        "merge-tools.jjc.edit-args=[\"diff\",\"$left\",\"$right\",\"$output\"]".into(),
    ]
}

fn text_editor_config() -> Vec<String> {
    vec![
        "--config".into(),
        format!(
            "ui.editor=[{},\"edit\",\"--line\",\"$line\",\"--\",\"$path\"]",
            toml_string(jjc())
        ),
    ]
}

fn merge_editor_config() -> Vec<String> {
    vec![
        "--config".into(),
        "ui.merge-editor=\"jjc\"".into(),
        "--config".into(),
        format!("merge-tools.jjc.program={}", toml_string(jjc())),
        "--config".into(),
        "merge-tools.jjc.merge-args=[\"merge\",\"$left\",\"$base\",\"$right\",\"$output\",\"--marker-length\",\"$marker_length\",\"--path\",\"$path\"]".into(),
    ]
}

fn marker_merge_editor_config() -> Vec<String> {
    let mut config = merge_editor_config();
    config.extend([
        "--config".into(),
        "merge-tools.jjc.merge-tool-edits-conflict-markers=true".into(),
        "--config".into(),
        "merge-tools.jjc.conflict-marker-style=\"git\"".into(),
    ]);
    config
}

fn jjc() -> &'static str {
    env!("CARGO_BIN_EXE_jjc")
}

fn toml_string(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

fn assert_success(output: Output) {
    assert_success_ref(&output);
}

fn assert_success_ref(output: &Output) {
    assert!(
        output.status.success(),
        "status: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
