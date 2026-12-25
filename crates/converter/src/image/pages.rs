//! Pictures as the pages of a PDF.

use crate::pdf_file::{Builder, text_string};

const PAGE_W: f32 = 595.28;
const PAGE_H: f32 = 841.89;

pub enum ImageData {
    /// JPEG data embedded as it is (DCTDecode); `components` is 1 or 3. `icc`
    /// is there when the colours are not sRGB.
    Jpeg {
        data: Vec<u8>,
        components: u8,
        icc: Option<Vec<u8>>,
    },
    /// Raw 8-bit RGB with optional 8-bit alpha, Flate-compressed.
    Rgb {
        rgb: Vec<u8>,
        alpha: Option<Vec<u8>>,
    },
}

/// One A4 page per image, oriented to match, scaled to fit the margins but
/// never enlarged past its natural size at 96 DPI.
pub struct ImagePages {
    b: Builder,
    catalog: usize,
    pages: usize,
    kids: Vec<usize>,
}

impl ImagePages {
    pub fn new() -> Self {
        let mut b = Builder::new();
        let catalog = b.reserve();
        let pages = b.reserve();
        ImagePages {
            b,
            catalog,
            pages,
            kids: Vec::new(),
        }
    }

    pub fn add(&mut self, width: u32, height: u32, data: ImageData) {
        let landscape = width > height;
        let (pw, ph) = if landscape {
            (PAGE_H, PAGE_W)
        } else {
            (PAGE_W, PAGE_H)
        };
        let margin = 36.0;
        let natural = (width as f32 * 0.75, height as f32 * 0.75);
        let scale = ((pw - 2.0 * margin) / natural.0)
            .min((ph - 2.0 * margin) / natural.1)
            .min(1.0);
        let (dw, dh) = (natural.0 * scale, natural.1 * scale);
        let (dx, dy) = ((pw - dw) / 2.0, (ph - dh) / 2.0);

        let (b, pages_id) = (&mut self.b, self.pages);
        let image = match data {
            ImageData::Jpeg {
                data,
                components,
                icc,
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
        let ops = format!("q {dw:.2} 0 0 {dh:.2} {dx:.2} {dy:.2} cm /Im1 Do Q\n");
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
