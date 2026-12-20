use std::{
    fs,
    io::{ErrorKind, Read},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use minijinja::Environment;

use super::PAGE;

pub(super) fn load(env: &mut Environment<'static>, directory: Option<&Path>) -> Result<()> {
    if let Some(source) = directory.map(read).transpose()?.flatten() {
        env.add_template_owned(PAGE, source)
            .context("parse public template page.html")?;
    } else {
        env.add_template(PAGE, include_str!("../page.html"))?;
    }
    Ok(())
}

fn read(directory: &Path) -> Result<Option<String>> {
    let directory = directory
        .canonicalize()
        .context("open public template directory")?;
    ensure!(
        directory.is_dir(),
        "public template directory must be a directory"
    );
    let path = directory.join(PAGE);
    let info = match fs::symlink_metadata(&path) {
        Ok(info) => info,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).context("inspect public template page.html"),
    };
    ensure!(
        info.is_file(),
        "public template page.html must be a regular file"
    );
    const MAX_SIZE: u64 = 256 << 10;
    let mut source = String::new();
    fs::File::open(path)
        .context("open public template page.html")?
        .take(MAX_SIZE + 1)
        .read_to_string(&mut source)
        .context("read public template page.html")?;
    ensure!(
        source.len() as u64 <= MAX_SIZE,
        "public template page.html exceeds 256 KiB"
    );
    Ok(Some(source))
}
