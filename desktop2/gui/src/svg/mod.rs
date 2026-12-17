
use iced::widget::svg::{Handle};

pub use iced::widget::svg::{Svg};

pub struct SvgBytes<const N: usize>(&'static [u8; N]);

impl SvgBytes<335> {
    pub const CHEVRON_UP: Self = Self(include_bytes!("files/chevron-up.svg"));
}

impl SvgBytes<336> {
    pub const CHEVRON_DOWN: Self = Self(include_bytes!("files/chevron-down.svg"));
}

impl<const N: usize> From<SvgBytes<N>> for Svg<'_> {
    fn from(svg_bytes: SvgBytes<N>) -> Self {
        Svg::new(Handle::from_memory(svg_bytes.0))
    }
}