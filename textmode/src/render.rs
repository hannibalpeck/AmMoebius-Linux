use crate::basics::Cell;
use crate::document::TextDocument;
use crate::font::BitmapFont;

/// Pixels, 8 bits per channel, RGB (no alpha).
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

/// Render the cell rectangle starting at (x0, y0), `columns` by `rows` cells, at 1 pixel per font pixel.
pub fn render(doc: &TextDocument, x0: i64, y0: i64, columns: usize, rows: usize) -> Image {
    render_with_palette(doc, &doc.palette, x0, y0, columns, rows)
}

/// Like `render`, with a different palette.
pub fn render_with_palette(doc: &TextDocument, palette: &[crate::basics::Rgb], x0: i64, y0: i64, columns: usize, rows: usize) -> Image {
    let color = |i: u32| palette.get(i as usize).copied().unwrap_or(crate::basics::Rgb::BLACK);
    render_with_colors(doc, &color, &color, x0, y0, columns, rows)
}

/// Like `render`, with every character in `text` on `background` (Amiga Mode: black on Workbench blue).
pub fn render_workbench(doc: &TextDocument, background: crate::basics::Rgb, text: crate::basics::Rgb, x0: i64, y0: i64, columns: usize, rows: usize) -> Image {
    render_with_colors(doc, &|_| text, &|_| background, x0, y0, columns, rows)
}

fn render_with_colors(
    doc: &TextDocument,
    fg_color: &dyn Fn(u32) -> crate::basics::Rgb,
    bg_color: &dyn Fn(u32) -> crate::basics::Rgb,
    x0: i64,
    y0: i64,
    columns: usize,
    rows: usize,
) -> Image {
    let font = &doc.font;
    let (fw, fh) = (BitmapFont::WIDTH, font.height);
    let width = columns * fw;
    let height = rows * fh;
    let mut pixels = vec![0u8; width * height * 3];
    for cy in 0..rows {
        let y = y0 + cy as i64;
        for cx in 0..columns {
            let x = x0 + cx as i64;
            let mut cell = if doc.contains(x, y) { doc.get(x as usize, y as usize) } else { Cell::BLANK };
            // Without ice colours, bright backgrounds mean blink: show the normal colour.
            if !doc.ice_colors && cell.bg > 7 && cell.bg < 16 {
                cell.bg -= 8;
            }
            let fg = fg_color(cell.fg);
            let bg = bg_color(cell.bg);
            for gy in 0..fh {
                let mut bits = font.row(cell.code, gy);
                if cell.style != 0 {
                    bits = styled(bits, cell.style, gy, fh);
                }
                let mut p = ((cy * fh + gy) * width + cx * fw) * 3;
                for gx in 0..fw {
                    let c = if bits & (0x80 >> gx) != 0 { fg } else { bg };
                    pixels[p] = c.r;
                    pixels[p + 1] = c.g;
                    pixels[p + 2] = c.b;
                    p += 3;
                }
            }
        }
    }
    Image { width, height, pixels }
}

/// One pixel row of a character with Amiga-style bold, italic and underline, kept inside the cell.
/// Italic shifts the rows above the baseline (3/4 of the height) right, by up to 3 pixels at the top.
/// Bold adds a copy one pixel to the right. Underline fills the bottom row.
pub fn styled(bits: u8, style: u8, row: usize, height: usize) -> u8 {
    use crate::basics::style::{BOLD, ITALIC, UNDERLINE};
    let mut b = bits;
    if style & ITALIC != 0 {
        let baseline = (height * 3 / 4).max(1);
        if row < baseline {
            b >>= (baseline - row) * 3 / baseline;
        }
    }
    if style & BOLD != 0 {
        b |= b >> 1;
    }
    if style & UNDERLINE != 0 && row + 1 == height {
        b = 0xFF;
    }
    b
}
