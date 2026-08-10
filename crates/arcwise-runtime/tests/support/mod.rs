use std::{fs, path::Path};

use arcwise_contracts::Sha256Digest;

pub fn workspace_source_hash(repository: &Path) -> Result<Sha256Digest, String> {
    let mut files = Vec::new();
    collect_files(repository, repository, &mut files)?;
    files.sort();
    let mut framed = Vec::new();
    for path in files {
        let relative = path
            .strip_prefix(repository)
            .map_err(|_| format!("source path {} is outside the repository", path.display()))?;
        let relative = relative.to_string_lossy();
        let content = fs::read(&path)
            .map_err(|error| format!("could not read source {}: {error}", path.display()))?;
        append_frame(&mut framed, relative.as_bytes())?;
        append_frame(&mut framed, &content)?;
    }
    Ok(Sha256Digest::hash_bytes(&framed))
}

fn collect_files(
    repository: &Path,
    directory: &Path,
    files: &mut Vec<std::path::PathBuf>,
) -> Result<(), String> {
    for entry in fs::read_dir(directory)
        .map_err(|error| format!("could not read source directory: {error}"))?
    {
        let entry = entry.map_err(|error| format!("could not read source entry: {error}"))?;
        let path = entry.path();
        let relative = path
            .strip_prefix(repository)
            .map_err(|_| format!("source path {} is outside the repository", path.display()))?;
        if excluded(relative) {
            continue;
        }
        let file_type = entry
            .file_type()
            .map_err(|error| format!("could not inspect source entry: {error}"))?;
        if file_type.is_dir() {
            collect_files(repository, &path, files)?;
        } else if file_type.is_file() {
            files.push(path);
        }
    }
    Ok(())
}

fn excluded(relative: &Path) -> bool {
    relative == Path::new(".git")
        || relative.starts_with(".git/")
        || relative == Path::new("target")
        || relative.starts_with("target/")
        || relative == Path::new("docs/e2e-evidence")
        || relative.starts_with("docs/e2e-evidence/")
        || relative.file_name().and_then(|name| name.to_str()) == Some(".DS_Store")
}

fn append_frame(output: &mut Vec<u8>, value: &[u8]) -> Result<(), String> {
    let length = u64::try_from(value.len()).map_err(|_| "source frame is too large".to_owned())?;
    output.extend_from_slice(&length.to_be_bytes());
    output.extend_from_slice(value);
    Ok(())
}
