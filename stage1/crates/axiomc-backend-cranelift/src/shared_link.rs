//! Isolated Linux caller for a scalar read from a shared integer view.
use super::{int_slice_stdin, shared_int_main, shared_int_slice, link_object, temporary_output_path, write_output_file};
use std::error::Error;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;
use std::process::Command;

pub fn compile_shared_exit(
    data: &[Option<i64>], start: usize, count: usize, index: usize,
    edges: &[(&str, Option<&str>)], object: &Path, binary: &Path,
) -> Result<(), Box<dyn Error>> {
    let caller = shared_int_main::emit_shared_int_main(data, start, count, index)?;
    let chain = shared_int_slice::emit_shared_int_chain(edges)?;
    let input = int_slice_stdin::emit_int_slice_stdin()?;
    let dir = temporary_output_path(object);
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let result = (|| -> Result<(), Box<dyn Error>> {
        write_output_file(&dir.join("caller.o"), caller)?;
        write_output_file(&dir.join("chain.o"), chain)?;
        write_output_file(&dir.join("input.o"), input)?;
        let output = Command::new("cc")
            .current_dir(&dir)
            .args(["-r", "-nostdlib", "caller.o", "chain.o", "input.o", "-o", "bundle.o"])
            .output()?;
        if !output.status.success() {
            return Err(format!("shared slice link: {}", String::from_utf8_lossy(&output.stderr)).into());
        }
        write_output_file(object, fs::read(dir.join("bundle.o"))?)?;
        Ok(())
    })();
    let cleanup = fs::remove_dir_all(&dir);
    result?;
    cleanup?;
    link_object(object, binary)?;
    Ok(())
}
