//! Text of a PDF, line by line as it stands on the page: the cells of one table
//! row end up on one line, which a reading order by text block would tear
//! apart. Scans hold no text and are refused with that reason.

use std::io::{Read as _, Write as _};
use std::path::Path;
use std::process::{ExitCode, Stdio};
use std::time::Duration;

use pdf_extract::{MediaBox, OutputDev, OutputError, Transform};

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use crate::{CoreError, Result};

const MAX_PDF_BYTES: u64 = 30 * 1024 * 1024;
const MAX_PAGES: usize = 50;
const TIMEOUT: Duration = Duration::from_secs(60);
/// Fewer letters and digits than this in a whole document: it is a picture.
const MIN_LETTERS: usize = 20;

/// Argument that turns AIWM's own program into the PDF reader.
const READER_ARG: &str = "--read-pdf";
/// Where the reader gives up, before the computer runs out.
const READER_MEMORY_BYTES: u64 = 1024 * 1024 * 1024;
const READER_STACK_BYTES: usize = 16 * 1024 * 1024;
const REFUSED: u8 = 3;

/// The PDF is somebody else's file, and a crafted one can exhaust the stack,
/// the memory or the patience of any parser. So it is read in a process of its
/// own: the worst it can end is that one.
pub async fn text_of(path: &Path) -> Result<String> {
    let bytes = load(path).await?;
    if cfg!(test) {
        // A test binary cannot stand in for the reader; `tests/pdf_reader.rs`
        // covers the process.
        return extract(&bytes);
    }
    read_apart(bytes).await
}

async fn load(path: &Path) -> Result<Vec<u8>> {
    // Not a device or a pipe, which never end.
    if !tokio::fs::metadata(path).await?.is_file() {
        return Err(refusal("this is not a file"));
    }
    let mut bytes = Vec::new();
    let file = tokio::fs::File::open(path).await?;
    file.take(MAX_PDF_BYTES + 1).read_to_end(&mut bytes).await?;
    if bytes.len() as u64 > MAX_PDF_BYTES {
        return Err(refusal(format!(
            "the PDF is larger than {} MB",
            MAX_PDF_BYTES / 1024 / 1024
        )));
    }
    Ok(bytes)
}

async fn read_apart(bytes: Vec<u8>) -> Result<String> {
    let mut cmd = tokio::process::Command::new(std::env::current_exe()?);
    cmd.arg(READER_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    let mut child = cmd.spawn()?;
    let mut stdin = child.stdin.take();
    let work = async {
        let send = async move {
            if let Some(stdin) = &mut stdin {
                // A reader that has given up closes its end early.
                let _ = stdin.write_all(&bytes).await;
            }
        };
        tokio::join!(send, child.wait_with_output()).1
    };
    let done = tokio::time::timeout(TIMEOUT, work)
        .await
        .map_err(|_| refusal("reading this PDF takes too long"))??;
    let said = String::from_utf8_lossy(&done.stdout).into_owned();
    match done.status.code() {
        Some(0) => Ok(said),
        Some(code) if code == i32::from(REFUSED) => Err(refusal(said)),
        _ => {
            tracing::warn!(status = %done.status, "the PDF reader gave up");
            Err(refusal(
                "this PDF is damaged or built in a way AIWM cannot read",
            ))
        }
    }
}

/// Call first in `main`: when this process was started as the PDF reader, it
/// does that job (PDF in on stdin, text out on stdout) and returns the exit
/// code to end with.
pub fn run_as_reader() -> Option<ExitCode> {
    if std::env::args_os().nth(1)? != READER_ARG {
        return None;
    }
    std::thread::spawn(watch_memory);
    let work = std::thread::Builder::new()
        .stack_size(READER_STACK_BYTES)
        .spawn(|| {
            let mut bytes = Vec::new();
            std::io::stdin().lock().read_to_end(&mut bytes)?;
            extract(&bytes)
        });
    let (text, code) = match work.map(std::thread::JoinHandle::join) {
        Ok(Ok(Ok(text))) => (text, ExitCode::SUCCESS),
        Ok(Ok(Err(CoreError::Config(why)))) => (why, ExitCode::from(REFUSED)),
        _ => return Some(ExitCode::FAILURE),
    };
    let written = std::io::stdout().lock().write_all(text.as_bytes());
    Some(written.map_or(ExitCode::FAILURE, |()| code))
}

fn watch_memory() {
    let Ok(pid) = sysinfo::get_current_pid() else {
        return;
    };
    let mut system = sysinfo::System::new();
    loop {
        system.refresh_processes_specifics(
            sysinfo::ProcessesToUpdate::Some(&[pid]),
            false,
            sysinfo::ProcessRefreshKind::nothing().with_memory(),
        );
        if system
            .process(pid)
            .is_some_and(|p| p.memory() > READER_MEMORY_BYTES)
        {
            std::process::exit(1);
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn refusal(message: impl Into<String>) -> CoreError {
    CoreError::Config(message.into())
}

fn extract(bytes: &[u8]) -> Result<String> {
    let unreadable = |e: &dyn std::fmt::Display| refusal(format!("not a readable PDF: {e}"));
    let doc = pdf_extract::Document::load_mem(bytes).map_err(|e| unreadable(&e))?;
    if doc.is_encrypted() {
        return Err(refusal("the PDF is protected with a password"));
    }
    if doc.get_pages().len() > MAX_PAGES {
        return Err(refusal(format!("the PDF has more than {MAX_PAGES} pages")));
    }
    let mut pages = Pages::default();
    pdf_extract::output_doc(&doc, &mut pages).map_err(|e| unreadable(&e))?;
    let text = pages.done.join("\n\n");
    if text.chars().filter(|c| c.is_alphanumeric()).count() < MIN_LETTERS {
        return Err(refusal(
            "there is no text in this PDF, it is probably a scan; scans are not supported yet",
        ));
    }
    Ok(text)
}

#[derive(Debug, Clone)]
struct Glyph {
    x: f64,
    /// Upwards, as in the PDF.
    y: f64,
    end: f64,
    size: f64,
    text: String,
}

#[derive(Default)]
struct Pages {
    glyphs: Vec<Glyph>,
    done: Vec<String>,
}

impl OutputDev for Pages {
    fn begin_page(
        &mut self,
        _page_num: u32,
        _media_box: &MediaBox,
        _art_box: Option<(f64, f64, f64, f64)>,
    ) -> std::result::Result<(), OutputError> {
        self.glyphs.clear();
        Ok(())
    }

    fn end_page(&mut self) -> std::result::Result<(), OutputError> {
        let page = lay_out(std::mem::take(&mut self.glyphs));
        if !page.is_empty() {
            self.done.push(page);
        }
        Ok(())
    }

    fn output_character(
        &mut self,
        trm: &Transform,
        width: f64,
        _spacing: f64,
        font_size: f64,
        char: &str,
    ) -> std::result::Result<(), OutputError> {
        let size = font_size.abs() * (trm.m11 * trm.m22 - trm.m12 * trm.m21).abs().sqrt();
        if [trm.m31, trm.m32, width, size]
            .iter()
            .all(|n| n.is_finite())
        {
            self.glyphs.push(Glyph {
                x: trm.m31,
                y: trm.m32,
                end: trm.m31 + width * size,
                size,
                text: char.to_owned(),
            });
        }
        Ok(())
    }

    fn begin_word(&mut self) -> std::result::Result<(), OutputError> {
        Ok(())
    }
    fn end_word(&mut self) -> std::result::Result<(), OutputError> {
        Ok(())
    }
    fn end_line(&mut self) -> std::result::Result<(), OutputError> {
        Ok(())
    }
}

/// Glyphs to lines: top to bottom, left to right. A gap wider than a word space
/// becomes two spaces, so columns stay apart.
fn lay_out(mut glyphs: Vec<Glyph>) -> String {
    glyphs.retain(|g| !g.text.trim().is_empty() && g.size > 0.0);
    glyphs.sort_by(|a, b| b.y.total_cmp(&a.y));

    let mut lines: Vec<Vec<Glyph>> = Vec::new();
    for g in glyphs {
        // Compared with the line's first glyph, not its last: a line must not
        // creep down the page.
        let is_same_line = lines
            .last()
            .and_then(|l| l.first())
            .is_some_and(|f| f.y - g.y < 0.45 * f.size.min(g.size));
        match lines.last_mut() {
            Some(line) if is_same_line => line.push(g),
            _ => lines.push(vec![g]),
        }
    }
    lines
        .into_iter()
        .map(write_line)
        .collect::<Vec<_>>()
        .join("\n")
}

fn write_line(mut line: Vec<Glyph>) -> String {
    line.sort_by(|a, b| a.x.total_cmp(&b.x));
    let mut out = String::new();
    let mut previous: Option<&Glyph> = None;
    for g in &line {
        if let Some(p) = previous {
            // Bold faked by printing twice, a hair apart.
            if p.text == g.text && (g.x - p.x).abs() < 0.1 * g.size {
                continue;
            }
            let gap = (g.x - p.end) / g.size.max(p.size);
            if gap > 0.9 {
                out.push_str("  ");
            } else if gap > 0.15 {
                out.push(' ');
            }
        }
        out.push_str(g.text.trim());
        previous = Some(g);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(x: f64, y: f64, text: &str) -> Vec<Glyph> {
        text.chars()
            .enumerate()
            .map(|(i, c)| {
                #[allow(clippy::cast_precision_loss)]
                let x = x + i as f64 * 5.0;
                Glyph {
                    x,
                    y,
                    end: x + 5.0,
                    size: 10.0,
                    text: c.to_string(),
                }
            })
            .collect()
    }

    #[test]
    fn cells_drawn_column_by_column_come_out_row_by_row() {
        let glyphs = [
            word(0.0, 700.0, "Beratung"),
            word(0.0, 680.0, "Buch"),
            word(300.0, 700.5, "95,00"),
            word(300.0, 680.0, "18,69"),
            word(43.0, 700.0, "vor"),
        ]
        .concat();
        assert_eq!(lay_out(glyphs), "Beratung vor  95,00\nBuch  18,69");
    }

    #[test]
    fn text_printed_twice_for_bold_is_read_once() {
        let mut glyphs = word(0.0, 10.0, "Summe");
        glyphs.extend(word(0.3, 10.0, "Summe"));
        assert_eq!(lay_out(glyphs), "Summe");
    }

    #[tokio::test]
    async fn a_file_that_is_no_pdf_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("x.pdf");
        std::fs::write(&path, b"%PDF-1.7 nonsense").unwrap();
        assert!(matches!(
            text_of(&path).await.unwrap_err(),
            CoreError::Config(_)
        ));
    }
}
