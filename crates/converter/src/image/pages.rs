//! Pictures as the pages of a PDF.

use formats::{Paper, PaperSize, PaperTurn};
use image::metadata::Orientation;

use crate::pdf_file::{Builder, text_string};

pub enum ImageData {
    /// JPEG data embedded as it is (DCTDecode); `components` is 1 or 3. `icc`
    /// is there when the colours are not sRGB. `turn` makes it upright.
    Jpeg {
        data: Vec<u8>,
        components: u8,
        icc: Option<Vec<u8>>,
        turn: Orientation,
    },
    /// Raw 8-bit RGB with optional 8-bit alpha, Flate-compressed.
    Rgb {
        rgb: Vec<u8>,
        alpha: Option<Vec<u8>>,
    },
}

/// One page for each picture, scaled to fit the margins but never enlarged
/// past its natural size at 96 DPI.
pub struct ImagePages {
    b: Builder,
    catalog: usize,
    pages: usize,
    kids: Vec<usize>,
    paper: Paper,
}

/// The matrix that puts the unit square, which a picture fills in PDF, where
/// the upright picture belongs, itself a unit square.
fn upright(turn: Orientation) -> [f32; 6] {
    match turn {
        Orientation::NoTransforms => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
        Orientation::FlipHorizontal => [-1.0, 0.0, 0.0, 1.0, 1.0, 0.0],
        Orientation::Rotate180 => [-1.0, 0.0, 0.0, -1.0, 1.0, 1.0],
        Orientation::FlipVertical => [1.0, 0.0, 0.0, -1.0, 0.0, 1.0],
        Orientation::Rotate90FlipH => [0.0, -1.0, -1.0, 0.0, 1.0, 1.0],
        Orientation::Rotate90 => [0.0, -1.0, 1.0, 0.0, 0.0, 1.0],
        Orientation::Rotate270FlipH => [0.0, 1.0, 1.0, 0.0, 0.0, 0.0],
        Orientation::Rotate270 => [0.0, 1.0, -1.0, 0.0, 1.0, 0.0],
    }
}

impl ImagePages {
    pub fn new(paper: Paper) -> Self {
        let mut b = Builder::new();
        let catalog = b.reserve();
        let pages = b.reserve();
        ImagePages {
            b,
            catalog,
            pages,
            kids: Vec::new(),
            paper,
        }
    }

    /// `width` and `height` are those of the upright picture.
    pub fn add(&mut self, [width, height]: [u32; 2], data: ImageData) {
        let natural = (width as f32 * 0.75, height as f32 * 0.75);
        let margin = self.paper.margin.clamp(0.0, 200.0);
        let sheet = match self.paper.size {
            PaperSize::A4 => Some((595.28, 841.89)),
            PaperSize::Letter => Some((612.0, 792.0)),
            PaperSize::Picture => None,
        };
        let (pw, ph) = match sheet {
            Some((short, long)) => {
                let wide = match self.paper.turn {
                    PaperTurn::Fit => width > height,
                    PaperTurn::Portrait => false,
                    PaperTurn::Landscape => true,
                };
                if wide { (long, short) } else { (short, long) }
            }
            None => {
                // Readers stop at 14,400 points a side.
                let scale = (14_000.0 / natural.0.max(natural.1)).min(1.0);
                (
                    natural.0 * scale + 2.0 * margin,
                    natural.1 * scale + 2.0 * margin,
                )
            }
        };
        let scale = ((pw - 2.0 * margin) / natural.0)
            .min((ph - 2.0 * margin) / natural.1)
            .min(1.0);
        let (dw, dh) = (natural.0 * scale, natural.1 * scale);
        let (dx, dy) = ((pw - dw) / 2.0, (ph - dh) / 2.0);

        // The size of the data, which may lie on its side.
        let turn = match &data {
            ImageData::Jpeg { turn, .. } => *turn,
            ImageData::Rgb { .. } => Orientation::NoTransforms,
        };
        let (width, height) = if turn.to_exif() >= 5 {
            (height, width)
        } else {
            (width, height)
        };
        let (b, pages_id) = (&mut self.b, self.pages);
        let image = match data {
            ImageData::Jpeg {
                data,
                components,
                icc,
                turn: _,
            } => {
                let device = if components == 1 {
                    "/DeviceGray"
                } else {
                    "/DeviceRGB"
                };
                let cs = match icc {
                    Some(icc) => {
                        let profile =
                            b.stream(&format!("/N {components} /Alternate {device}"), &icc, true);
                        format!("[/ICCBased {profile} 0 R]")
                    }
                    None => device.to_string(),
                };
                b.stream(
                &format!(
                    "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace {cs} /BitsPerComponent 8 /Filter /DCTDecode"
                ),
                &data,
                false,
            )
            }
            ImageData::Rgb { rgb, alpha } => {
                let smask = alpha.map(|a| {
                b.stream(
                    &format!(
                        "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent 8"
                    ),
                    &a,
                    true,
                )
            });
                let smask = smask.map_or(String::new(), |id| format!(" /SMask {id} 0 R"));
                b.stream(
                &format!(
                    "/Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceRGB /BitsPerComponent 8{smask}"
                ),
                &rgb,
                true,
            )
            }
        };
        let [a, b1, c, d, e, f] = upright(turn);
        let ops = format!(
            "q {:.2} {:.2} {:.2} {:.2} {:.2} {:.2} cm /Im1 Do Q\n",
            a * dw,
            b1 * dh,
            c * dw,
            d * dh,
            e * dw + dx,
            f * dh + dy
        );
        let content = b.stream("", ops.as_bytes(), true);
        let page = b.add(format!(
        "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Contents {content} 0 R /Resources << /XObject << /Im1 {image} 0 R >> >> >>"
    ));
        self.kids.push(page);
    }

    pub fn finish(mut self) -> Vec<u8> {
        let kids: String = self.kids.iter().map(|k| format!("{k} 0 R ")).collect();
        self.b.set(
            self.pages,
            format!(
                "<< /Type /Pages /Kids [{kids}] /Count {} >>",
                self.kids.len()
            )
            .into_bytes(),
        );
        self.b.set(
            self.catalog,
            format!("<< /Type /Catalog /Pages {} 0 R >>", self.pages).into_bytes(),
        );
        let info = self
            .b
            .add(format!("<< /Producer {} >>", text_string("Transfigure")));
        self.b.finish(self.catalog, info)
    }
}
