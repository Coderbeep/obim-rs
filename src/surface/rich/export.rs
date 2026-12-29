//! A small snapshot of the editor's admitted image resources. Keep the
//! mutable UI cache and all GPUI entities out of the PDF worker.
use super::{PlainTextEditor, folder, images, loader, objects, resources};
use std::path::PathBuf;

#[derive(Clone, Default)]
pub struct PrintResources {
    base: Option<PathBuf>,
    scope: Option<folder::Scope>,
    staged: images::Staged,
}

impl PlainTextEditor {
    pub fn print_resources(&self) -> PrintResources {
        let Some(state) = &self.markdown else {
            return PrintResources::default();
        };
        let assets = &state.cache.borrow().assets;
        PrintResources {
            base: assets.base.clone(),
            scope: assets.directory.scope.clone(),
            staged: assets.staged.clone(),
        }
    }
}

pub struct PrintImage {
    pub pixels: image::RgbaImage,
    pub width: f32,
    pub height: f32,
}

impl PrintImage {
    fn from_picture(picture: objects::Picture) -> Option<Self> {
        let size = picture.image.size(0);
        let mut bytes = picture.image.as_bytes(0)?.to_vec();
        for pixel in bytes.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
        }
        Some(Self {
            pixels: image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, bytes)?,
            width: picture.width,
            height: picture.height,
        })
    }
}

impl PrintResources {
    pub fn picture(&self, destination: &str, wiki: bool) -> Option<PrintImage> {
        let raw = if wiki {
            destination
        } else {
            destination.split(['?', '#']).next()?
        };
        let key = resources::relative(raw, wiki)?;
        images::Input::file(std::path::Path::new(&key))?;
        let staged = self.staged.share(&key);
        let path = if staged.is_some() {
            key
        } else {
            let mut directory = resources::Directory::default();
            directory.scope = self.scope.clone();
            directory.image_name(destination, wiki)?
        };
        let picture = loader::read_picture(
            self.base.as_deref(),
            self.scope.as_ref(),
            staged.as_deref(),
            &path,
            None,
        )
        .ok()?;
        PrintImage::from_picture(picture)
    }
}

#[derive(Default)]
pub struct PrintMath(Option<latex_rust::MathFont>);

impl PrintMath {
    pub fn typeset(&mut self, expression: &str, display: bool, dark: bool) -> Option<PrintImage> {
        PrintImage::from_picture(self.preview(expression, display, dark)?)
    }

    /// The same bounded renderer as the editor, retaining its native preview texture.
    pub fn preview(
        &mut self,
        expression: &str,
        display: bool,
        dark: bool,
    ) -> Option<super::PreviewImage> {
        let tree = objects::typeset(
            &mut self.0,
            expression.trim(),
            display,
            dark,
            if display { 17 } else { 14 },
        )?;
        objects::rasterize(&tree, &[])
    }
}
