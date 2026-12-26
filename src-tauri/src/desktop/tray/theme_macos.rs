//! Keep the 18pt status item independent of the full-resolution Dock icon.
use super::badge_icon::bounded_tray_image;
use tauri::image::Image;

struct Entry {
    png: Vec<u8>,
    image: Image<'static>,
}

/// One entry per theme. Compare the actual bytes, not the theme name: an
/// updated asset must invalidate the corresponding native bitmap.
#[derive(Default)]
pub(super) struct ThemeIcons {
    current: Option<Entry>,
    previous: Option<Entry>,
}

impl ThemeIcons {
    pub(super) fn apply(
        &mut self,
        png: Vec<u8>,
        install: impl FnOnce(Image<'static>) -> Result<(), String>,
    ) -> Result<(), String> {
        self.apply_with(png, decode, install)
    }

    fn apply_with(
        &mut self,
        png: Vec<u8>,
        load: impl FnOnce(&[u8]) -> Result<Image<'static>, String>,
        install: impl FnOnce(Image<'static>) -> Result<(), String>,
    ) -> Result<(), String> {
        if self.current.as_ref().is_some_and(|entry| entry.png == png) {
            return Ok(());
        }
        // On failure the frontend can fall back to tray.setIcon directly.
        // Do not claim that any cached image is still installed in that case.
        let old = self.current.take();
        let next = match self.previous.take() {
            Some(entry) if entry.png == png => entry,
            _ => Entry {
                image: load(&png)?,
                png,
            },
        };
        install(next.image.clone())?;
        self.previous = old;
        self.current = Some(next);
        Ok(())
    }
}

fn decode(png: &[u8]) -> Result<Image<'static>, String> {
    let image = Image::from_bytes(png).map_err(|err| err.to_string())?;
    Ok(bounded_tray_image(&image))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retina_tray_bitmap_is_bounded_and_preserves_alpha() {
        let large = Image::new_owned([30, 60, 90, 128].repeat(256 * 128), 256, 128);
        let small = bounded_tray_image(&large);
        assert_eq!((small.width(), small.height()), (64, 32));
        assert_eq!(small.rgba(), [30, 60, 90, 128].repeat(64 * 32));
    }

    #[test]
    fn unchanged_themes_skip_decode_and_install_and_failures_retry() {
        let mut icons = ThemeIcons::default();
        let mut decodes = 0;
        let mut writes = Vec::new();
        let mut apply = |id: u8| {
            icons.apply_with(
                vec![id],
                |bytes| {
                    decodes += 1;
                    Ok(Image::new_owned(vec![bytes[0]; 4], 1, 1))
                },
                |image| {
                    let pixel = image.rgba()[0];
                    writes.push(pixel);
                    Ok(())
                },
            )
        };
        for id in [1, 2, 1, 2] {
            for _ in 0..1000 {
                apply(id).unwrap();
            }
        }
        assert_eq!(decodes, 2);
        assert_eq!(writes, [1, 2, 1, 2]);

        let mut attempts = 0;
        for _ in 0..2 {
            assert!(icons
                .apply_with(
                    vec![3],
                    |_| Ok(Image::new_owned(vec![3; 4], 1, 1)),
                    |_| {
                        attempts += 1;
                        Err("install".into())
                    }
                )
                .is_err());
        }
        assert_eq!(attempts, 2);
        assert!(icons
            .apply(vec![0], |_| panic!("invalid PNG installed"))
            .is_err());
    }
}
