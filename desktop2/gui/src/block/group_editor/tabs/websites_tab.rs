
use std::iter;
use std::sync::{Arc};

use daemon::browser::{BrowserExe};

use iced::{Element, Length, Padding};
use iced::alignment::{Vertical};
use iced::widget::{button, column, Image, row, scrollable, Space, text, text_input};

use native_messaging::{Server, ServerConn, ServerMessage};

use crate::action;
use crate::svg::{Svg, SvgBytes};
use crate::utils::{LENGTH_UNIT, vertical_scrollable};

use super::common;


pub enum CustomAction {

}

#[derive(Clone)]
pub enum Message {
    AddInputtedWebsite(String),
    ModifyInputtedWebsiteText(String),
    RemoveSelectedWebsite{ idx: usize },
    ToggleSupportedBrowsersInfo
}

pub type CA = CustomAction;
pub type Action = action::Action<CA, Message>;

#[derive(Debug)]
pub struct WebsitesTab {
    inputted_website_text: String,
    selected_websites: Vec<Arc<str>>
}

impl WebsitesTab {
    pub fn new() -> Self {
        Self {
            inputted_website_text: String::new(),
            selected_websites: Vec::new()
        }
    }
    pub fn with_selected_websites(selected_websites: Vec<Arc<str>>) -> Self {
        Self {
            inputted_website_text: String::new(),
            selected_websites
        }
    }
}

impl WebsitesTab {
    pub fn update(&mut self, message: Message) -> Action {
        match message {
            Message::AddInputtedWebsite(website) => {
                if self.selected_websites
                    .iter()
                    .find(|s| ***s == *website)
                    .is_some()
                {
                    return Action::none();
                }
                
                self.selected_websites.push(website.into());

                Action::none()
            }
            Message::ModifyInputtedWebsiteText(inputted_website_text) => {
                self.inputted_website_text = inputted_website_text;

                Action::none()
            }
            Message::RemoveSelectedWebsite { idx } => {
                self.selected_websites.remove(idx);

                Action::none()
            }
            Message::ToggleSupportedBrowsersInfo => {
                todo!()
            }
        }
    }
}














impl WebsitesTab {
    pub fn view(&self, is_group_blocked: bool) -> Element<'_, Message> {
        let website_selection = website_selection(&self.inputted_website_text);
        let rswvs = removable_selected_websites_vertical_scrollable(&self.selected_websites, is_group_blocked);

        column![website_selection, rswvs]
            .into()
    }   
}

fn supported_browsers_info(is_expanded: bool) -> Element<'static, Message> {
    let chevron: Svg = if is_expanded {
        SvgBytes::CHEVRON_UP.into()
    } else {
        SvgBytes::CHEVRON_DOWN.into()
    };

    let expandable_text = button(row!["ⓘ Supported browsers", chevron])
        .on_press_with(|| Message::ToggleSupportedBrowsersInfo);

    let expanded_column = {
        const SUPPORTED_BROWSERS: [&str; 5] = ["Brave", "Chrome", "Edge", "Firefox", "Opera GX"];


    };

    expandable_text.into()
}

fn website_selection(inputted_website_text: &str) -> Element<'_, Message> {
    let website_text_input = text_input("youtube.com", inputted_website_text)
        .on_input(Message::ModifyInputtedWebsiteText);

    let add_inputted_website_button = button("Add")
        .on_press_with(|| Message::AddInputtedWebsite(inputted_website_text.to_string()));
    
    row![website_text_input, add_inputted_website_button]
        .align_y(Vertical::Center)
        .into()
}

fn removable_selected_websites_vertical_scrollable<'a, S: AsRef<str>>(selected_websites: &'a [S], is_group_blocked: bool) -> Element<'a, Message> {
    let header = iter::once(Element::from("Selected websites"));

    let selected_websites = selected_websites
        .iter()
        .enumerate()
        .map(|(i, selected_website)| {
            const ICON_IMAGE: Option<Image> = None;
            let on_press = move || Message::RemoveSelectedWebsite { idx: i };

            common::selected_removable_target_row(ICON_IMAGE, selected_website.as_ref(), on_press, is_group_blocked)
        });

    vertical_scrollable(header.chain(selected_websites))
        .into()
}


impl WebsitesTab {
    pub fn into_websites(self) -> Vec<Arc<str>> {
        self.selected_websites
    }
}