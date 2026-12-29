use std::{
    env,
    error::Error,
    fs::File,
    io::{self, BufWriter, Write},
    num::NonZeroU64,
    path::Path,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const ITERATIONS: u8 = 5;

fn windows_zip(stage: &Path, output: &Path) -> Result<(), Box<dyn Error>> {
    let mut zip = ZipWriter::new(BufWriter::new(File::create_new(output)?));
    // The zip crate reserves levels 1 through 9 for conventional Deflate.
    let options = SimpleFileOptions::default()
        .system(zip::System::Dos)
        .compression_method(CompressionMethod::Deflated)
        .compression_level(Some(9 + i64::from(ITERATIONS)))
        .with_zopfli_buffer(Some(256 * 1024));
    for name in ["statwisp.exe", "LICENSE", "statwisp.portable"] {
        let mut source = File::open(stage.join(name))?;
        zip.start_file(name, options)?;
        io::copy(&mut source, &mut zip)?;
    }
    zip.finish()?.flush()?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = env::args_os().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [kind, stage, output] if kind == "zip" => windows_zip(stage.as_ref(), output.as_ref()),
        [kind, output] if kind == "gzip" => {
            let options = zopfli::Options {
                iteration_count: NonZeroU64::try_from(u64::from(ITERATIONS))?,
                ..Default::default()
            };
            let mut file = BufWriter::new(File::create_new(output)?);
            zopfli::compress(options, zopfli::Format::Gzip, io::stdin().lock(), &mut file)?;
            file.flush()?;
            Ok(())
        }
        _ => Err("Usage: statwisp-archive zip STAGE OUTPUT | gzip OUTPUT < INPUT".into()),
    }
}
