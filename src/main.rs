use anyhow::Result;
use clap::Parser;
use image::{
    EncodableLayout,
    ExtendedColorType::Rgba8,
    GenericImageView, ImageEncoder, Pixel, RgbaImage,
    codecs::png::{CompressionType::Uncompressed, FilterType::NoFilter, PngEncoder},
    imageops::{self, FilterType::Nearest},
};
use oxipng::Options;
use std::{io::Write, os::unix::fs::MetadataExt, path::PathBuf};

/// fix assets by reducing high-res pixel art to low-res
/// then cropped empty pixels from the edges.
#[derive(Parser)]
struct Cli {
    /// operate in safe mode (create .out files instead of overwriting sources)
    #[clap(short, long)]
    safe: bool,

    /// the (png) files to process
    files: Vec<PathBuf>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let align = cli
        .files
        .iter()
        .map(|p| p.file_name().unwrap().to_str().unwrap().chars().count())
        .max()
        .unwrap();
    for path in cli.files {
        process(path, align, cli.safe)?;
    }
    Ok(())
}

fn log_img_size(mut w: impl Write, img: &RgbaImage) -> Result<()> {
    // write!(w, "{:>4}x{:<4}", img.width(), img.height(),)?;
    write!(w, "{}x{}", img.width(), img.height(),)?;
    w.flush()?;
    Ok(())
}

fn process(mut path: PathBuf, align: usize, safe: bool) -> Result<()> {
    let old_size = std::fs::metadata(&path)?.size();

    let mut img = image::open(&path)?.into_rgba8();
    let mut stdout = std::io::stdout().lock();
    write!(
        stdout,
        "{:>align$}: [",
        path.file_name().unwrap().to_str().unwrap(),
    )?;
    log_img_size(&mut stdout, &img)?;

    if let Some(reduced) = try_reduce(&img) {
        img = reduced;
        write!(stdout, " -> ")?;
        log_img_size(&mut stdout, &img)?;
    }

    if let Some(cropped) = try_crop_empty(&img) {
        img = cropped;
        write!(stdout, " -> ")?;
        log_img_size(&mut stdout, &img)?;
    }

    let mut buffer = vec![];
    PngEncoder::new_with_quality(&mut buffer, Uncompressed, NoFilter).write_image(
        img.as_bytes(),
        img.width(),
        img.height(),
        Rgba8,
    )?;

    let optimized = oxipng::optimize_from_memory(&buffer, &Options::max_compression())?;
    let new_size = optimized.len() as u64;

    if old_size <= new_size {
        write!(stdout, "] (untouched)")?;
    } else {
        write!(
            stdout,
            "] ({} -> {})",
            fmt_size(old_size as f64),
            fmt_size(new_size as f64)
        )?;
        if safe {
            let new_name = format!(
                "{}.out.{}",
                path.file_prefix().unwrap().to_str().unwrap(),
                path.extension().unwrap().to_str().unwrap(),
            );
            path = path.with_file_name(new_name);
        };
        std::fs::write(path, optimized)?;
    }

    println!();
    Ok(())
}

pub fn fmt_size(mut size: f64) -> String {
    if size < 1000. {
        return format!("{:.0}B", size);
    }
    size /= 1000.;

    if size < 1000. {
        return format!("{:.1}KB", size);
    }
    size /= 1000.;

    if size < 1000. {
        return format!("{:.2}MB", size);
    }
    return "TOO FUCKING BIG".to_string();
}

fn try_reduce(img: &RgbaImage) -> Option<RgbaImage> {
    for i in (2..img.width().max(img.height())).rev() {
        if let Some(reduced) = try_reduce_by(&img, i) {
            return Some(reduced);
        }
    }
    None
}

fn try_reduce_by(img: &RgbaImage, i: u32) -> Option<RgbaImage> {
    if !img.width().is_multiple_of(i) || !img.height().is_multiple_of(i) {
        return None;
    }
    let w = img.width() / i;
    let h = img.height() / i;
    for y in 0..h {
        for x in 0..w {
            let view = imageops::crop_imm(img, x * i, y * i, i, i);
            let target = view.pixels().next().unwrap().2;
            if view.pixels().any(|p| p.2 != target) {
                return None;
            }
        }
    }
    Some(imageops::resize(img, w, h, Nearest))
}

fn try_crop_empty(img: &RgbaImage) -> Option<RgbaImage> {
    let (mut x1, mut y1, mut x2, mut y2) = (img.width(), img.height(), 0, 0);
    for (y, row) in img.rows().enumerate() {
        for (x, _) in row.enumerate().filter(|(_, p)| p.alpha() != 0) {
            x1 = x1.min(x as u32);
            y1 = y1.min(y as u32);
            x2 = x2.max(x as u32);
            y2 = y2.max(y as u32);
        }
    }
    x1 = x1.min(x2);
    y1 = y1.min(y2);

    if x1 == 0 && x2 == 0 && x2 + 1 == img.width() && y2 + 1 == img.width() {
        None
    } else {
        Some(imageops::crop_imm(img, x1, y1, x2 - x1 + 1, y2 - y1 + 1).to_image())
    }
}
