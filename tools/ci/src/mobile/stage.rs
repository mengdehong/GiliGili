use anyhow::{Context, Result, ensure};
use std::{fs, path::Path, time::SystemTime};

const TREES: [&str; 6] = ["apps/android", "apps/mobile", "apps/tvos", "ui/nsh", "shared", "assets"];

fn copy_tree(root: &Path, work: &Path, temp: &Path, tree: &Path, trusted: bool) -> Result<()> {
    fs::create_dir_all(temp.join(tree))?;
    for entry in fs::read_dir(root.join(tree))? {
        let entry = entry?;
        let name = entry.file_name();
        if matches!(
            name.to_str(),
            Some("dist" | "target" | ".gradle" | "__pycache__" | "local.properties")
        ) || (tree.starts_with("apps/android") && name == "build")
        {
            continue;
        }
        let path = tree.join(name);
        let source = entry.path();
        if source.is_dir() {
            copy_tree(root, work, temp, &path, trusted)?;
            continue;
        }
        let target = temp.join(&path);
        let previous = work.join(&path);
        if trusted
            && previous.is_file()
            && !previous.is_symlink()
            && fs::metadata(&source)?.len() == previous.metadata()?.len()
            && fs::read(&source)? == fs::read(&previous)?
        {
            fs::hard_link(previous, target)?;
        } else {
            fs::copy(source, &target)?;
            fs::File::open(target)?.set_modified(SystemTime::now())?;
        }
    }
    Ok(())
}

pub fn replace(root: &Path, work: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    let work = work.canonicalize()?;
    ensure!(
        work.ends_with("build/tvos/project")
            && !root.starts_with(&work)
            && !TREES.iter().any(|tree| work.starts_with(root.join(tree)))
            && !["apps", "ui", ".content-staged"]
                .iter()
                .any(|entry| work.join(entry).is_symlink()),
        "Expected an isolated Apple build directory"
    );
    let marker = work.join(".content-staged");
    let trusted = marker.is_file();
    let temp = tempfile::Builder::new().prefix(".stage-").tempdir_in(&work)?;
    for tree in TREES {
        copy_tree(&root, &work, temp.path(), Path::new(tree), trusted)
            .with_context(|| format!("Staging {tree}"))?;
    }
    for tree in TREES {
        let dest = work.join(tree);
        fs::create_dir_all(dest.parent().context("Missing staging parent")?)?;
        if dest.try_exists()? {
            fs::rename(&dest, temp.path().join(format!("{tree}.old")))?;
        }
        fs::rename(temp.path().join(tree), dest)?;
    }
    fs::File::create(marker)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_reuses_only_equal_files_and_drops_deleted_inputs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let work = root.join(".mobile/build/tvos/project");
        fs::create_dir_all(&work)?;
        for tree in TREES {
            fs::create_dir_all(root.join(tree))?;
        }
        fs::create_dir_all(root.join("apps/android/app/build"))?;
        fs::create_dir_all(root.join("shared/storage/target"))?;
        fs::write(root.join("shared/file"), "before")?;
        fs::write(root.join("shared/deleted"), "x")?;
        assert!(replace(root, root).is_err());
        let nested = root.join("shared/build/tvos/project");
        fs::create_dir_all(&nested)?;
        assert!(replace(root, &nested).is_err());
        replace(root, &work)?;
        assert!(!work.join("apps/android/app/build").exists());
        assert!(!work.join("shared/storage/target").exists());
        let file = work.join("shared/file");
        fs::File::open(&file)?.set_modified(SystemTime::UNIX_EPOCH)?;
        fs::remove_file(root.join("shared/deleted"))?;
        replace(root, &work)?;
        assert!(!work.join("shared/deleted").exists());
        assert_eq!(file.metadata()?.modified()?, SystemTime::UNIX_EPOCH);
        fs::write(root.join("shared/file"), "change")?;
        fs::File::open(root.join("shared/file"))?.set_modified(SystemTime::UNIX_EPOCH)?;
        replace(root, &work)?;
        assert_eq!(fs::read_to_string(&file)?, "change");
        assert!(file.metadata()?.modified()? > SystemTime::UNIX_EPOCH);
        Ok(())
    }
}
