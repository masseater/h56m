use std::ffi::OsStr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, anyhow, bail, ensure};
use gix::objs::Kind;
use gix::open::Options;
use gix::{ObjectId, Repository, ThreadSafeRepository};

const PATCH: [&str; 5] = ["-p", "--no-ext-diff", "--no-textconv", "--no-renames", "--"];
const NO_ALLOCATION_LIMIT: &str = "gitoxide.objects.allocLimitIfReducedTrust=0";

pub fn caught<T>(work: impl FnOnce() -> Result<T>) -> Result<T> {
    catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied());
        Err(anyhow!(
            "the repository could not be read: {}",
            message.unwrap_or("panic without a message")
        ))
    })
}

fn refuse_empty(replace_ref_base: Option<&OsStr>) -> Result<()> {
    ensure!(
        replace_ref_base.is_none_or(|base| !base.is_empty()),
        "GIT_REPLACE_REF_BASE is empty. Unset it, or name where the replacement refs are, such as \
         refs/replace/"
    );
    Ok(())
}

fn reading() -> Options {
    Options::default().config_overrides([NO_ALLOCATION_LIMIT])
}

pub fn open(root: &Path) -> Result<ThreadSafeRepository> {
    refuse_empty(std::env::var_os("GIT_REPLACE_REF_BASE").as_deref())?;
    Ok(ThreadSafeRepository::open_opts(root, reading())?)
}

pub fn commit_of(repository: &Repository, revision: &str) -> Result<ObjectId> {
    Ok(repository
        .rev_parse_single(revision)
        .with_context(|| format!("unknown revision {revision:?}"))?
        .object()?
        .peel_to_commit()
        .with_context(|| format!("{revision:?} is not a commit"))?
        .id)
}

pub fn head_of(repository: &Repository) -> Result<Option<ObjectId>> {
    let head = repository.head()?;
    if !head.is_detached() {
        return Ok(head.try_into_peeled_id()?.map(gix::Id::detach));
    }
    let Some(mut id) = head.id().map(gix::Id::detach) else {
        return Ok(None);
    };
    loop {
        let object = repository.find_object(id)?;
        if object.kind != Kind::Tag {
            return Ok(Some(id));
        }
        id = object.to_tag_ref_iter().target_id()?;
    }
}

fn is_partial(repository: &Repository) -> bool {
    let config = repository.config_snapshot();
    config.string("extensions.partialClone").is_some()
        || config
            .plumbing()
            .sections_by_name("remote")
            .into_iter()
            .flatten()
            .any(|remote| {
                remote.contains_value_name("promisor")
                    || remote.contains_value_name("partialCloneFilter")
            })
}

pub fn let_git_fetch(repository: &Repository, command: &[&str]) -> Result<()> {
    if !is_partial(repository) {
        return Ok(());
    }
    let output = Command::new("git")
        .args(command)
        .args(PATCH)
        .current_dir(repository.workdir().unwrap_or_else(|| repository.git_dir()))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(std::process::Child::wait_with_output)
        .context("git could not start")?;
    if !output.status.success() {
        bail!(
            "git could not fetch the files that this partial clone lacks: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;

    use gix::Repository;
    use gix::objs::{Kind, Write};
    use gix::sec::Trust;

    use super::{caught, head_of, open, reading, refuse_empty};
    use crate::scan_git::{Changes, GitSource};

    fn initialized() -> (tempfile::TempDir, Repository) {
        let directory = tempfile::tempdir().unwrap();
        let repository = gix::init(directory.path()).unwrap();
        (directory, repository)
    }

    fn detach(repository: &Repository, kind: Kind, object: &[u8]) -> gix::ObjectId {
        let id = repository.objects.write_buf(kind, object).unwrap();
        let head = repository.git_dir().join("HEAD");
        std::fs::write(head, format!("{id}\n")).unwrap();
        id
    }

    #[test]
    fn a_panic_becomes_an_error_that_carries_its_message() {
        let refusal = |message: Option<&'static str>| {
            let panics = || match message {
                Some(message) => std::panic::panic_any(message),
                None => std::panic::panic_any(0),
            };
            caught::<()>(panics).unwrap_err().to_string()
        };
        let refused = refusal(Some("broken"));
        assert_eq!(refused, "the repository could not be read: broken");
        assert!(refusal(None).contains("panic without a message"));
        assert_eq!(caught(|| Ok(1)).unwrap(), 1);
    }

    #[test]
    fn a_base_of_replacements_that_is_empty_is_refused_instead_of_ending_the_process() {
        assert!(refuse_empty(None).is_ok());
        assert!(refuse_empty(Some(OsStr::new("refs/replace/"))).is_ok());
        let refusal = refuse_empty(Some(OsStr::new(""))).unwrap_err();
        assert!(refusal.to_string().contains("GIT_REPLACE_REF_BASE"));
        let (directory, repository) = initialized();
        let config = "[gitoxide \"objects\"]\n\treplaceRefBase = \"\"\n";
        std::fs::write(repository.git_dir().join("config"), config).unwrap();
        let refusal = Changes::read(directory.path(), &GitSource::Staged).err();
        assert!(refusal.unwrap().to_string().contains("could not be read"));
    }

    #[test]
    fn a_head_detached_at_a_damaged_tag_is_an_error() {
        let (directory, repository) = initialized();
        detach(&repository, Kind::Tag, b"damaged");
        assert!(head_of(&repository).is_err());
        assert!(Changes::read(directory.path(), &GitSource::Staged).is_err());
    }

    #[test]
    fn a_head_detached_at_a_tag_of_a_tag_is_the_tagged_object() {
        let (_directory, repository) = initialized();
        assert_eq!(head_of(&repository).unwrap(), None);
        let blob = detach(&repository, Kind::Blob, b"text");
        assert_eq!(head_of(&repository).unwrap(), Some(blob));
        let tag = |kind, target| format!("object {target}\ntype {kind}\ntag t\n\n");
        let inner = detach(&repository, Kind::Tag, tag("blob", blob).as_bytes());
        detach(&repository, Kind::Tag, tag("tag", inner).as_bytes());
        assert_eq!(head_of(&repository).unwrap(), Some(blob));
    }

    #[test]
    fn a_repository_of_another_user_is_read_without_a_limit_on_the_size_of_objects() {
        let (directory, repository) = initialized();
        let large = vec![b'x'; 16 * 1_024 * 1_024 + 1];
        let id = repository.objects.write_buf(Kind::Blob, &large).unwrap();
        let read = |options: gix::open::Options| {
            let options = options.with_enforced_trust(Trust::Reduced);
            let repository = options.open(directory.path()).unwrap();
            repository.find_object(id).map(|object| object.data.len())
        };
        assert!(read(gix::open::Options::default()).is_err());
        assert_eq!(read(reading()).unwrap(), large.len());
        assert!(open(directory.path()).is_ok());
    }
}
