//! Change selection for `--dirty-only` and `--since`.
//!
//! The selection is computed from `.git` metadata only: the index stat data is
//! used for the working tree, and commit/tree/blob objects (loose or packed)
//! are read directly for `--since`. No git binary and no project code is run.
//!
//! Limits: index format v4 (path compression) and repositories whose objects
//! cannot be decoded are treated as "unknown", and the project is kept.

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use flate2::read::ZlibDecoder;
use ignore::WalkBuilder;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use sha1::{Digest, Sha1};

use crate::config::{Result, Settings};
use crate::scanner::{Project, ignore_set};

pub struct Selection {
    pub projects: Vec<Project>,
    /// Human readable notes about projects that could not be filtered.
    pub notes: Vec<String>,
}

pub fn filter(
    projects: Vec<Project>,
    since: Option<&str>,
    dirty_only: bool,
    settings: &Settings,
) -> Result<Selection> {
    let mut selected = Vec::new();
    let mut notes = Vec::new();
    let mut known = 0usize;
    // One object store and one tree walk per repository: a monorepo with many
    // projects reads each pack and walks each tree once, not once per project.
    let mut states: HashMap<PathBuf, RepoState> = HashMap::new();

    for project in projects {
        let Some(repo) = Repo::find(&project.root) else {
            notes.push(format!(
                "{}: not inside a git repository, kept",
                project.root.display()
            ));
            selected.push(project);
            continue;
        };
        let state = states
            .entry(repo.common.clone())
            .or_insert_with(|| RepoState::new(&repo.common));

        let mut keep = true;
        if dirty_only {
            match repo.dirty(&project.root, settings, state) {
                Some(true) => {}
                Some(false) => keep = false,
                None => notes.push(format!(
                    "{}: cannot read the git index, kept",
                    project.root.display()
                )),
            }
        }
        if keep {
            if let Some(reference) = since {
                match repo.changed_since(&project.root, reference, settings, state) {
                    Some(true) => {
                        known += 1;
                    }
                    Some(false) => {
                        known += 1;
                        keep = false;
                    }
                    None => {
                        // A ref that resolves but cannot be walked far enough
                        // (HEAD~5 in a two-commit repository) is not an error.
                        if repo.ref_known(reference, state) {
                            known += 1;
                        }
                        notes.push(format!(
                            "{}: cannot evaluate changes since {reference}, kept",
                            project.root.display()
                        ));
                    }
                }
            }
        }
        if keep {
            selected.push(project);
        }
    }

    // A ref that no repository knows would silently audit everything; treat it
    // as a usage error instead.
    if let Some(reference) = since {
        if known == 0 {
            return Err(format!(
                "cannot resolve git ref \"{reference}\" in any scanned repository (use a branch, tag, remote ref, HEAD~N or a commit SHA)"
            )
            .into());
        }
    }

    Ok(Selection {
        projects: selected,
        notes,
    })
}

/// Per-repository caches shared by every project inside it.
struct RepoState {
    store: Store,
    trees: HashMap<String, HashMap<String, String>>,
}

impl RepoState {
    fn new(common: &Path) -> Self {
        Self {
            store: Store::open(common),
            trees: HashMap::new(),
        }
    }

    /// `path -> blob sha` for the tree of `reference`, walked once per run.
    fn tree(&mut self, repo: &Repo, reference: &str) -> Option<&HashMap<String, String>> {
        if !self.trees.contains_key(reference) {
            let commit = repo.resolve(&mut self.store, reference)?;
            let (kind, body) = self.store.object(&commit)?;
            if kind != "commit" {
                return None;
            }
            let tree = commit_tree(&body)?;
            let mut files = HashMap::new();
            self.store.walk_tree(&tree, "", &mut files)?;
            self.trees.insert(reference.to_string(), files);
        }
        self.trees.get(reference)
    }
}

struct Repo {
    work: PathBuf,
    git_dir: PathBuf,
    common: PathBuf,
}

impl Repo {
    fn find(start: &Path) -> Option<Self> {
        for directory in start.ancestors().take(8) {
            let git = directory.join(".git");
            let git_dir = if git.is_dir() {
                git
            } else if git.is_file() {
                let contents = fs::read_to_string(&git).ok()?;
                let target = contents.lines().find_map(|line| {
                    line.trim()
                        .strip_prefix("gitdir:")
                        .map(|value| value.trim().to_string())
                })?;
                let path = PathBuf::from(target);
                if path.is_absolute() {
                    path
                } else {
                    directory.join(path)
                }
            } else {
                continue;
            };

            let common = if git_dir.join("commondir").is_file() {
                let contents = fs::read_to_string(git_dir.join("commondir")).ok()?;
                let path = PathBuf::from(contents.trim());
                if path.is_absolute() {
                    path
                } else {
                    git_dir.join(path)
                }
            } else {
                git_dir.clone()
            };

            return Some(Self {
                work: directory.to_path_buf(),
                git_dir,
                common,
            });
        }
        None
    }

    fn prefix(&self, project: &Path) -> Option<String> {
        let stripped = project.strip_prefix(&self.work).ok()?;
        Some(stripped.to_string_lossy().replace('\\', "/"))
    }

    /// Whether the working tree under `project` differs from the index.
    fn dirty(&self, project: &Path, settings: &Settings, state: &mut RepoState) -> Option<bool> {
        let entries = read_index(&self.git_dir.join("index"))?;
        let tracked: HashSet<String> = entries.iter().map(|entry| entry.path.clone()).collect();
        let prefix = self.prefix(project)?;

        for entry in &entries {
            if !under(&entry.path, &prefix) {
                continue;
            }
            let path = self.work.join(&entry.path);
            let Ok(metadata) = fs::metadata(&path) else {
                return Some(true);
            };
            let modified = metadata
                .modified()
                .ok()?
                .duration_since(UNIX_EPOCH)
                .ok()?
                .as_secs();
            if metadata.len() != u64::from(entry.size) || modified != entry.mtime {
                return Some(true);
            }
        }

        if untracked(project, settings, self)
            .iter()
            .any(|path| !tracked.contains(&key(&prefix, path)))
        {
            return Some(true);
        }

        // A staged change matches the index, so it is invisible above: compare
        // the index blobs with the HEAD tree instead.
        self.staged(&entries, &prefix, state)
    }

    /// Whether the index under `prefix` differs from the `HEAD` tree.
    fn staged(&self, entries: &[IndexEntry], prefix: &str, state: &mut RepoState) -> Option<bool> {
        let head = fs::read_to_string(self.git_dir.join("HEAD")).ok()?;
        let head = head.trim();
        let head_sha = match head.strip_prefix("ref:") {
            Some(reference) => self.read_ref(reference.trim()),
            None if is_sha(head) => Some(head.to_ascii_lowercase()),
            None => None,
        };
        if head_sha.is_none() {
            // No commit yet: everything in the index is a staged addition.
            return Some(entries.iter().any(|entry| under(&entry.path, prefix)));
        }

        // `HEAD` was just resolved above, so the cached walk is reused.
        let files = state.tree(self, "HEAD")?;

        let tracked: HashSet<&str> = entries.iter().map(|entry| entry.path.as_str()).collect();
        for entry in entries {
            if !under(&entry.path, prefix) {
                continue;
            }
            if files.get(&entry.path) != Some(&entry.sha) {
                return Some(true);
            }
        }

        Some(
            files
                .keys()
                .any(|path| under(path, prefix) && !tracked.contains(path.as_str())),
        )
    }

    /// Whether the working tree under `project` differs from the tree of
    /// `reference`.
    fn changed_since(
        &self,
        project: &Path,
        reference: &str,
        settings: &Settings,
        state: &mut RepoState,
    ) -> Option<bool> {
        let files = state.tree(self, reference)?;

        let prefix = self.prefix(project)?;
        for (path, sha) in files {
            if !under(path, &prefix) {
                continue;
            }
            let Ok(contents) = fs::read(self.work.join(path)) else {
                return Some(true);
            };
            if blob_sha(&contents) != *sha {
                return Some(true);
            }
        }

        Some(
            untracked(project, settings, self)
                .iter()
                .any(|path| !files.contains_key(&key(&prefix, path))),
        )
    }

    /// Whether the base ref of `reference` exists in this repository.
    fn ref_known(&self, reference: &str, state: &mut RepoState) -> bool {
        let (base, _) = split_revision(reference.trim());
        self.peel(&mut state.store, base).is_some()
    }

    fn resolve(&self, store: &mut Store, reference: &str) -> Option<String> {
        let reference = reference.trim();
        if reference.is_empty() {
            return None;
        }
        let (base, steps) = split_revision(reference);

        let mut sha = self.peel(store, base)?;
        for _ in 0..steps {
            let (kind, body) = store.object(&sha)?;
            if kind != "commit" {
                return None;
            }
            sha = first_parent(&body)?;
        }
        Some(sha)
    }

    fn peel(&self, store: &mut Store, name: &str) -> Option<String> {
        // A ref wins over an object prefix, as in git; a short SHA is resolved
        // only when no branch, tag or remote has that name.
        let mut sha = self.read_ref(name).or_else(|| store.resolve_prefix(name))?;
        for _ in 0..4 {
            let (kind, body) = store.object(&sha)?;
            match kind.as_str() {
                "commit" => return Some(sha),
                "tag" => sha = tag_target(&body)?,
                _ => return None,
            }
        }
        None
    }

    fn read_ref(&self, name: &str) -> Option<String> {
        if is_sha(name) {
            return Some(name.to_ascii_lowercase());
        }

        let candidates = [
            self.git_dir.join(name),
            self.common.join(name),
            self.common.join("refs").join("heads").join(name),
            self.common.join("refs").join("tags").join(name),
            self.common.join("refs").join("remotes").join(name),
        ];
        for candidate in candidates {
            let Ok(contents) = fs::read_to_string(&candidate) else {
                continue;
            };
            let first = contents.lines().next()?.trim().to_string();
            if let Some(target) = first.strip_prefix("ref:") {
                return self.read_ref(target.trim());
            }
            if is_sha(&first) {
                return Some(first.to_ascii_lowercase());
            }
        }

        let contents = fs::read_to_string(self.common.join("packed-refs")).ok()?;
        for line in contents.lines() {
            let line = line.trim();
            if line.starts_with('#') || line.starts_with('^') {
                continue;
            }
            let Some((sha, reference)) = line.split_once(' ') else {
                continue;
            };
            let reference = reference.trim();
            if reference == name
                || reference == format!("refs/{name}")
                || reference == format!("refs/heads/{name}")
                || reference == format!("refs/tags/{name}")
                // Clones keep `origin/main` only in packed-refs.
                || reference == format!("refs/remotes/{name}")
            {
                return Some(sha.to_ascii_lowercase());
            }
        }
        None
    }
}

/// Committer timestamp (Unix seconds) of the commit `HEAD` points at.
///
/// Reads `.git/HEAD`, loose or packed refs, and loose or packed commit
/// objects; no git binary is executed.
pub fn head_commit_time(root: &Path) -> Option<i64> {
    let repo = Repo::find(root)?;
    let head = fs::read_to_string(repo.common.join("HEAD")).ok()?;
    let head = head.trim();
    let sha = match head.strip_prefix("ref:") {
        Some(reference) => repo.read_ref(reference.trim())?,
        None if is_sha(head) => head.to_ascii_lowercase(),
        None => return None,
    };

    let mut store = Store::open(&repo.common);
    let (kind, body) = store.object(&sha)?;
    if kind != "commit" {
        return None;
    }
    commit_time(&body)
}

fn commit_time(body: &[u8]) -> Option<i64> {
    let text = std::str::from_utf8(body).ok()?;
    let line = text.lines().find(|line| line.starts_with("committer "))?;
    let (_, rest) = line.split_once('>')?;
    rest.split_whitespace().next()?.parse().ok()
}

/// Files inside `project` that the index does not know about.
///
/// `.git/info/exclude` applies repository-wide, so its rules are matched from
/// the repository root even when the walk starts at a sub-project.
fn untracked(project: &Path, settings: &Settings, repo: &Repo) -> Vec<String> {
    let ignores = ignore_set(settings);
    let exclude = info_exclude(repo);
    let work = repo.work.clone();
    let mut builder = WalkBuilder::new(project);
    builder
        .hidden(false)
        .parents(false)
        .ignore(false)
        .git_ignore(true)
        .git_global(false)
        .git_exclude(false)
        .max_depth(Some(crate::scanner::file_depth(settings, 8)));

    let walker = builder.filter_entry(move |entry| {
        if entry.depth() == 0 {
            return true;
        }
        if let (Some(matcher), Ok(relative)) = (&exclude, entry.path().strip_prefix(&work)) {
            let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
            if matcher.matched(relative, is_dir).is_ignore() {
                return false;
            }
        }
        match entry.file_name().to_str() {
            Some(name) => !ignores.contains(name),
            None => true,
        }
    });

    let mut paths = Vec::new();
    for entry in walker.build().flatten() {
        if entry.depth() == 0
            || !entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
        {
            continue;
        }
        if let Ok(relative) = entry.path().strip_prefix(project) {
            paths.push(relative.to_string_lossy().replace('\\', "/"));
        }
    }
    paths
}

fn info_exclude(repo: &Repo) -> Option<Gitignore> {
    let path = repo.common.join("info").join("exclude");
    if !path.is_file() {
        return None;
    }
    let mut builder = GitignoreBuilder::new(&repo.work);
    // `add` reports the error as `Some`, so a successful add returns `None`.
    if builder.add(&path).is_some() {
        return None;
    }
    builder.build().ok()
}

struct IndexEntry {
    path: String,
    mtime: u64,
    size: u32,
    sha: String,
}

/// Files staged in the index under `root`, relative to `root`.
///
/// A repository may hold several projects; each project only sees its own
/// staged paths. An unreadable or v4 index returns no paths, and callers
/// handle the unknown as a limitation.
pub(crate) fn staged_paths(root: &Path) -> Vec<String> {
    let Some(repo) = Repo::find(root) else {
        return Vec::new();
    };
    let Some(entries) = read_index(&repo.git_dir.join("index")) else {
        return Vec::new();
    };
    let prefix = repo.prefix(root).unwrap_or_default();
    let mut paths: Vec<String> = entries
        .iter()
        .filter(|entry| under(&entry.path, &prefix))
        .map(|entry| {
            if prefix.is_empty() {
                entry.path.clone()
            } else {
                entry
                    .path
                    .strip_prefix(&format!("{prefix}/"))
                    .unwrap_or(&entry.path)
                    .to_string()
            }
        })
        .collect();
    paths.sort();
    paths.dedup();
    paths
}

fn read_index(path: &Path) -> Option<Vec<IndexEntry>> {
    let data = fs::read(path).ok()?;
    if data.len() < 12 || &data[0..4] != b"DIRC" {
        return None;
    }
    let version = u32::from_be_bytes(data[4..8].try_into().ok()?);
    if version == 4 {
        return None;
    }
    let count = u32::from_be_bytes(data[8..12].try_into().ok()?) as usize;

    let mut entries = Vec::with_capacity(count);
    let mut position = 12;
    for _ in 0..count {
        let start = position;
        let entry = data.get(position..position + 62)?;
        let mtime = u32::from_be_bytes(entry[8..12].try_into().ok()?);
        let size = u32::from_be_bytes(entry[36..40].try_into().ok()?);
        let sha = hex(entry.get(40..60)?);
        let flags = u16::from_be_bytes(entry[60..62].try_into().ok()?);

        let mut name_start = position + 62;
        if version >= 3 && flags & 0x4000 != 0 {
            name_start += 2;
        }
        let name_end = data.get(name_start..)?.iter().position(|byte| *byte == 0)? + name_start;
        let path = String::from_utf8_lossy(data.get(name_start..name_end)?).to_string();
        entries.push(IndexEntry {
            path,
            mtime: u64::from(mtime),
            size,
            sha,
        });

        // Entries are NUL-padded so that their length is a multiple of eight.
        let length = name_end - start + 1;
        position = start + length.div_ceil(8) * 8;
    }
    Some(entries)
}

/// Split `HEAD~2` or `main^` into the base ref and the number of first-parent
/// steps to walk. Both markers mean "walk to the parent".
fn split_revision(reference: &str) -> (&str, usize) {
    let Some(index) = reference.find(['~', '^']) else {
        return (reference, 0);
    };
    let steps = reference[index + 1..].trim();
    let count = if steps.is_empty() {
        1
    } else {
        steps.parse().unwrap_or(1)
    };
    (&reference[..index], count)
}

/// Index/tree key of a project-relative path.
fn key(prefix: &str, path: &str) -> String {
    if prefix.is_empty() {
        path.to_string()
    } else {
        format!("{prefix}/{path}")
    }
}

fn under(path: &str, prefix: &str) -> bool {
    prefix.is_empty()
        || path == prefix
        || (path.starts_with(prefix) && path.as_bytes().get(prefix.len()) == Some(&b'/'))
}

fn is_sha(value: &str) -> bool {
    (value.len() == 40 || value.len() == 64)
        && value.chars().all(|character| character.is_ascii_hexdigit())
}

fn blob_sha(contents: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(format!("blob {}\0", contents.len()).as_bytes());
    hasher.update(contents);
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn inflate(reader: impl Read) -> Option<Vec<u8>> {
    let mut decoder = ZlibDecoder::new(reader);
    let mut out = Vec::new();
    decoder.read_to_end(&mut out).ok()?;
    Some(out)
}

fn read_byte(reader: &mut impl Read) -> Option<u8> {
    let mut byte = [0u8; 1];
    reader.read_exact(&mut byte).ok()?;
    Some(byte[0])
}

fn commit_tree(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    text.lines()
        .next()?
        .strip_prefix("tree ")
        .map(|value| value.trim().to_ascii_lowercase())
}

fn first_parent(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    text.lines().find_map(|line| {
        line.strip_prefix("parent ")
            .map(|value| value.trim().to_ascii_lowercase())
    })
}

fn tag_target(body: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(body).ok()?;
    text.lines().find_map(|line| {
        line.strip_prefix("object ")
            .map(|value| value.trim().to_ascii_lowercase())
    })
}

/// Keep the decoded-object cache bounded on large repositories.
const OBJECT_CACHE_BYTES: usize = 16 * 1024 * 1024;

struct Store {
    common: PathBuf,
    packs: Vec<Pack>,
    cache: HashMap<String, (String, Vec<u8>)>,
    cache_order: VecDeque<String>,
    cache_bytes: usize,
}

impl Store {
    fn open(common: &Path) -> Self {
        let mut packs = Vec::new();
        let directory = common.join("objects").join("pack");
        if let Ok(entries) = fs::read_dir(&directory) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|value| value.to_str()) != Some("idx") {
                    continue;
                }
                if let Some(pack) = Pack::load(&path) {
                    packs.push(pack);
                }
            }
        }
        Self {
            common: common.to_path_buf(),
            packs,
            cache: HashMap::new(),
            cache_order: VecDeque::new(),
            cache_bytes: 0,
        }
    }

    /// The single object whose full SHA starts with `prefix`, if it is unique.
    fn resolve_prefix(&self, prefix: &str) -> Option<String> {
        let prefix = prefix.trim().to_ascii_lowercase();
        if prefix.len() < 4
            || prefix.len() >= 40
            || !prefix
                .chars()
                .all(|character| character.is_ascii_hexdigit())
        {
            return None;
        }
        let mut matches = BTreeSet::new();
        let directory = self.common.join("objects").join(&prefix[..2]);
        if let Ok(entries) = fs::read_dir(directory) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                let sha = format!("{}{name}", &prefix[..2]);
                if sha.len() == 40 && sha.starts_with(&prefix) {
                    matches.insert(sha);
                }
            }
        }
        for pack in &self.packs {
            for sha in pack.offsets.keys() {
                if sha.starts_with(&prefix) {
                    matches.insert(sha.clone());
                }
            }
        }
        if matches.len() == 1 {
            matches.into_iter().next()
        } else {
            None
        }
    }

    fn object(&mut self, sha: &str) -> Option<(String, Vec<u8>)> {
        if let Some(cached) = self.cache.get(sha) {
            return Some(cached.clone());
        }
        let mut found = None;
        if let Some(loose) = loose_object(&self.common, sha) {
            found = Some(loose);
        } else {
            for pack in &mut self.packs {
                if pack.contains(sha) {
                    found = pack.read(sha);
                    break;
                }
            }
        }
        let (kind, body) = found?;
        self.cache_object(sha, &kind, &body);
        Some((kind, body))
    }

    fn cache_object(&mut self, sha: &str, kind: &str, body: &[u8]) {
        let size = kind.len() + body.len();
        if size > OBJECT_CACHE_BYTES {
            return;
        }
        while self.cache_bytes + size > OBJECT_CACHE_BYTES {
            let Some(oldest) = self.cache_order.pop_front() else {
                break;
            };
            if let Some((old_kind, old_body)) = self.cache.remove(&oldest) {
                self.cache_bytes -= old_kind.len() + old_body.len();
            }
        }
        self.cache
            .insert(sha.to_string(), (kind.to_string(), body.to_vec()));
        self.cache_order.push_back(sha.to_string());
        self.cache_bytes += size;
    }

    /// Collect `path -> blob sha` for every file of a tree.
    fn walk_tree(
        &mut self,
        sha: &str,
        prefix: &str,
        files: &mut HashMap<String, String>,
    ) -> Option<()> {
        let (kind, body) = self.object(sha)?;
        if kind != "tree" {
            return None;
        }

        let mut position = 0;
        while position < body.len() {
            let space = body
                .get(position..)?
                .iter()
                .position(|byte| *byte == b' ')?
                + position;
            let mode = std::str::from_utf8(body.get(position..space)?).ok()?;
            let null = body.get(space + 1..)?.iter().position(|byte| *byte == 0)? + space + 1;
            let name = std::str::from_utf8(body.get(space + 1..null)?).ok()?;
            let entry_sha = hex(body.get(null + 1..null + 21)?);
            position = null + 21;

            let path = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix}/{name}")
            };

            if mode == "40000" || mode == "040000" {
                self.walk_tree(&entry_sha, &path, files)?;
            } else if mode != "160000" {
                files.insert(path, entry_sha);
            }
        }
        Some(())
    }
}

fn loose_object(common: &Path, sha: &str) -> Option<(String, Vec<u8>)> {
    if sha.len() < 4 {
        return None;
    }
    let path = common.join("objects").join(&sha[..2]).join(&sha[2..]);
    let raw = fs::read(path).ok()?;
    let inflated = inflate(raw.as_slice())?;

    let null = inflated.iter().position(|byte| *byte == 0)?;
    let header = std::str::from_utf8(inflated.get(..null)?).ok()?;
    let (kind, size) = header.split_once(' ')?;
    let size: usize = size.parse().ok()?;
    let body = inflated.get(null + 1..)?.to_vec();
    if body.len() != size {
        return None;
    }
    Some((kind.to_string(), body))
}

struct Pack {
    offsets: HashMap<String, u64>,
    file: fs::File,
}

impl Pack {
    fn load(index_path: &Path) -> Option<Self> {
        let index = fs::read(index_path).ok()?;
        if index.len() < 8 || &index[0..4] != b"\xfftOc" {
            return None;
        }
        if u32::from_be_bytes(index[4..8].try_into().ok()?) != 2 {
            return None;
        }

        let fanout_start = 8;
        let count = u32::from_be_bytes(
            index[fanout_start + 255 * 4..fanout_start + 256 * 4]
                .try_into()
                .ok()?,
        ) as usize;
        let sha_start = fanout_start + 256 * 4;
        let offset_start = sha_start + count * 20 + count * 4;
        let large_start = offset_start + count * 4;

        let mut offsets = HashMap::with_capacity(count);
        for entry in 0..count {
            let sha = hex(index.get(sha_start + entry * 20..sha_start + entry * 20 + 20)?);
            let raw = u32::from_be_bytes(
                index
                    .get(offset_start + entry * 4..offset_start + entry * 4 + 4)?
                    .try_into()
                    .ok()?,
            );
            let offset = if raw & 0x8000_0000 != 0 {
                let index_offset = (raw & 0x7fff_ffff) as usize;
                u64::from_be_bytes(
                    index
                        .get(large_start + index_offset * 8..large_start + index_offset * 8 + 8)?
                        .try_into()
                        .ok()?,
                )
            } else {
                u64::from(raw)
            };
            offsets.insert(sha, offset);
        }

        let file = fs::File::open(index_path.with_extension("pack")).ok()?;
        Some(Self { offsets, file })
    }

    fn contains(&self, sha: &str) -> bool {
        self.offsets.contains_key(sha)
    }

    fn read(&mut self, sha: &str) -> Option<(String, Vec<u8>)> {
        let offset = *self.offsets.get(sha)?;
        let (kind, body) = self.read_at(offset, 0)?;
        let kind = match kind {
            1 => "commit",
            2 => "tree",
            3 => "blob",
            4 => "tag",
            _ => return None,
        };
        Some((kind.to_string(), body))
    }

    fn read_at(&mut self, offset: u64, depth: usize) -> Option<(u8, Vec<u8>)> {
        if depth > 32 {
            return None;
        }
        let mut reader = self.file.try_clone().ok()?;
        reader.seek(SeekFrom::Start(offset)).ok()?;
        let mut byte = read_byte(&mut reader)?;

        let kind = (byte >> 4) & 0b111;
        let mut shift = 4;
        while byte & 0x80 != 0 {
            byte = read_byte(&mut reader)?;
            shift += 7;
            if shift > 63 {
                return None;
            }
        }

        match kind {
            1..=4 => {
                let body = inflate(&mut reader)?;
                Some((kind, body))
            }
            6 => {
                let mut byte = read_byte(&mut reader)?;
                let mut distance = u64::from(byte & 0x7f);
                while byte & 0x80 != 0 {
                    byte = read_byte(&mut reader)?;
                    distance = ((distance + 1) << 7) | u64::from(byte & 0x7f);
                }
                let delta = inflate(&mut reader)?;
                let base_offset = offset.checked_sub(distance)?;
                let (base_kind, base) = self.read_at(base_offset, depth + 1)?;
                Some((base_kind, apply_delta(&base, &delta)?))
            }
            7 => {
                let mut raw = [0u8; 20];
                reader.read_exact(&mut raw).ok()?;
                let base_sha = hex(&raw);
                let delta = inflate(&mut reader)?;
                let base_offset = *self.offsets.get(&base_sha)?;
                let (base_kind, base) = self.read_at(base_offset, depth + 1)?;
                Some((base_kind, apply_delta(&base, &delta)?))
            }
            _ => None,
        }
    }
}

fn apply_delta(base: &[u8], delta: &[u8]) -> Option<Vec<u8>> {
    let mut position = 0;
    let base_size = read_varint(delta, &mut position)?;
    let result_size = read_varint(delta, &mut position)?;
    if base_size as usize != base.len() {
        return None;
    }

    let mut out = Vec::with_capacity(result_size as usize);
    while position < delta.len() {
        let instruction = delta[position];
        position += 1;

        if instruction & 0x80 != 0 {
            let mut copy_offset = 0usize;
            let mut copy_size = 0usize;
            for byte_index in 0..4 {
                if instruction & (1 << byte_index) != 0 {
                    copy_offset |= usize::from(*delta.get(position)?) << (8 * byte_index);
                    position += 1;
                }
            }
            for byte_index in 0..3 {
                if instruction & (0x10 << byte_index) != 0 {
                    copy_size |= usize::from(*delta.get(position)?) << (8 * byte_index);
                    position += 1;
                }
            }
            if copy_size == 0 {
                copy_size = 0x10000;
            }
            let end = copy_offset.checked_add(copy_size)?;
            out.extend_from_slice(base.get(copy_offset..end)?);
        } else if instruction != 0 {
            let length = usize::from(instruction);
            out.extend_from_slice(delta.get(position..position + length)?);
            position += length;
        } else {
            return None;
        }
    }

    if out.len() != result_size as usize {
        return None;
    }
    Some(out)
}

fn read_varint(data: &[u8], position: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    let mut shift = 0;
    loop {
        let byte = *data.get(*position)?;
        *position += 1;
        value |= u64::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{apply_delta, read_index, under};

    #[test]
    fn prefix_matching() {
        assert!(under("src/main.rs", ""));
        assert!(under("src/main.rs", "src"));
        assert!(!under("srcx/main.rs", "src"));
        assert!(under("srcx/main.rs", "srcx"));
        assert!(under("src", "src"));
    }

    #[test]
    fn missing_index_is_unknown() {
        assert!(read_index(std::path::Path::new("/nonexistent/index")).is_none());
    }

    #[test]
    fn delta_copy_and_insert() {
        // copy the whole base (size 3), then insert "hi"
        let base = b"abc";
        let delta = [3u8, 5, 0x90, 3, 0x02, b'h', b'i'];
        assert_eq!(apply_delta(base, &delta).as_deref(), Some(&b"abchi"[..]));
    }
}
