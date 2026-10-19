
use std::sync::{LazyLock};

use iced::{Background, Color, Element, Length, Padding, Size};
use iced::font::{Font, Weight};
use iced::widget::{
    Button, button, column, Container, container, row, 
    Scrollable, scrollable, Text, text
};

#[macro_export]
macro_rules! tab_selection {
    ($currently_selected_tab:expr, $on_press:expr, $(($button_appearance:expr, $this_tab:expr)),+) => {
        let len = 0;

       $(
            len += 1;

       ),+ 

       
    };
}

#[macro_export]
macro_rules! make_uninteractable {
    ($($element:expr),+; $into_type:ty) => {
        ( $({
            let semi_transparent_layer = iced::widget::container(
                iced::widget::space().width(Length::Fill).height(Length::Fill)
            )                           
            .style(|_theme| {
                iced::widget::container::Style {
                    background: Some(
                        iced::Background::Color(iced::Color {
                            a: 0.4,
                            ..iced::Color::WHITE
                        })
                    ),
                    ..iced::widget::container::Style::default()
                }
            });

            let opaque = iced::widget::opaque(semi_transparent_layer);

            let stack = iced::widget::stack![
                $element,
                opaque
            ];

            <$into_type>::from(stack)
        }),+ )
    };
}

pub fn button_with_text<'a, M>(text_str: &'a str, message: M) -> Element<'a, M>
where
    M: Clone + 'a,
{
    let text = Text::new(text_str);
    let button = Button::new(text).on_press(message);

    button.into()
}

pub fn semi_bold_text<'a>(text_str: &'a str) -> Text<'a> {
    text(text_str)
        .font(Font {
            weight: Weight::Semibold,
            ..Font::DEFAULT
        })
}

pub fn bold_text<'a>(text_str: &'a str) -> Text<'a> {
    text(text_str)
        .font(Font {
            weight: Weight::Bold,
            ..Font::DEFAULT
        })
}


pub static SCREEN_SIZE: LazyLock<Size<u32>> = LazyLock::new(|| {
    let (w, h) = screen_size::get_primary_screen_size().unwrap();

    Size {
        width: w as u32,
        height: h as u32
    }
});

// Roughly 5 pixels on a 1080/720 px screen
pub static LENGTH_UNIT: LazyLock<f32> = LazyLock::new(|| {
    SCREEN_SIZE.width as f32 / 200.0
});

pub trait RedBackground<'a, M>: Into<Element<'a, M>> {
    fn red_background(self) -> Container<'a, M> {
        container(self).style(|_theme| {
            use container::Style;

            Style {
                background: Some(Background::Color(Color::from_rgba8(255, 0, 0, 0.7))),
                ..Style::default()
            }
        })
    }
}

impl<'a, M, T> RedBackground<'a, M> for T 
where 
    T: Into<Element<'a, M>>
{}

pub const DARK_BEIGE: Color = Color::from_rgb8(205, 170, 125);

pub trait Pad<'a, M>: Into<Element<'a, M>> + Sized {
    fn pad(self, padding: impl Into<Padding>) -> Container<'a, M> {
        container(self).padding(padding)
    }
    fn pad_x(self, padding: f32) -> Container<'a, M> {
        self.pad([0.0, padding])
    }
    fn pad_y(self, padding: f32) -> Container<'a, M> {
        self.pad([padding, 0.0])
    }
} 

impl<'a, M, T> Pad<'a, M> for T 
where 
    T: Into<Element<'a, M>>
{}

#[derive(Debug, Clone, Copy)]
pub struct IsTabActive(bool);

pub fn tab_button<'a, T, M>(
    button_appearance: impl Fn(IsTabActive) -> Element<'a, M>,
    current_selected_tab: T,
    this_tab: T,
    on_press: impl Fn() -> M + 'a
) -> Element<'a, M> 
where 
    M: 'a + Clone,
    T: Eq
{
    let is_tab_active = IsTabActive(this_tab == current_selected_tab);

    if is_tab_active.0 {
        button_appearance(is_tab_active)
    } else {
        Button::new(button_appearance(is_tab_active))
            .on_press_with(on_press)
            .padding(0)
            .into()
    }
}

pub fn tab_selection<'a, F, M, const N: usize, T>(
    button_appearances: [(F, T); N],
    current_selected_tab: T,
    on_press: impl Fn(T) -> M + 'a
) -> Element<'a, M> 
where 
    F: FnOnce(IsTabActive) -> Element<'a, M>,
    M: 'a + Clone,
    T: Eq
{   
    let tab_selection = button_appearances
        .into_iter()
        .map(|(button_appearance, this_tab)| {
            let is_tab_active = IsTabActive(this_tab == current_selected_tab);

            if is_tab_active.0 {
                button_appearance(is_tab_active)
            } else {
                button(button_appearance(is_tab_active))
                    .on_press(on_press(this_tab))
                    .into()
            }                  
        });

    row(tab_selection).into()
}

pub fn vertical_scrollable<'a, M: 'a>(elements: impl IntoIterator<Item = Element<'a, M>>) -> Scrollable<'a, M> {
    scrollable(column(elements.into_iter()))
        .spacing(0)
}
