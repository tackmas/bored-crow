use iced::advanced::text::{Fragment, IntoFragment};
use iced::{
    self, Background, Color, Element, Length, Padding, Size, Task,
    alignment::Vertical,
        widget::{
        Button, button, Checkbox, Column, Row, Scrollable, Space, Text, text, center_x, column,
        container, row, space, TextInput, text_input
    },
};
use iced::widget::image::{Handle, Image};

use crate::{make_uninteractable};
use crate::utils::{LENGTH_UNIT};


pub fn selected_removable_target_row<'a, M: Clone + 'a>(
    icon: Option<Image>,
    target_name: &'a str,
    on_press: impl Fn() -> M + 'a, 
    is_group_blocked: bool
) -> Element<'a, M>
{
    let button = row_button("Remove", on_press, is_group_blocked);

    row![
        icon, 
        row_text(target_name), 
        Space::new().width(Length::Fill), 
        button
    ]
    .align_y(Vertical::Center)
    .spacing(*LENGTH_UNIT / 2.0)
    .padding(*LENGTH_UNIT / 2.0)
    .into()    
}

pub fn row_text<M>(s: &str) -> Element<'_, M> {
    text(s)
        .size(*LENGTH_UNIT * 1.5)
        .align_y(Vertical::Center)
        .height(*LENGTH_UNIT * 2.0)
        .into()
}

pub fn row_button<'a, M: Clone + 'a>(
    button_text: &'a str, 
    on_press: impl Fn() -> M + 'a, 
    is_group_blocked: bool
) -> Element<'a, M> 
{
    let button_text = row_text(button_text);

    let button = button(button_text)
        .on_press_with(on_press)
        .padding(Padding::ZERO.horizontal(*LENGTH_UNIT / 2.0))
        .into();

    if is_group_blocked {
        make_uninteractable!(button; Element<_>)
    } else {
        button
    }
}