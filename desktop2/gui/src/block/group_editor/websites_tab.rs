
use std::iter;

use iced::{Element, Length, Padding};
use iced::alignment::{Vertical};
use iced::widget::{button, column, row, scrollable, Space, text, text_input};

use crate::action;
use crate::utils::{LENGTH_UNIT, vertical_scrollable};


pub enum CustomAction {

}

#[derive(Clone)]
pub enum Message {
    AddInputtedWebsite(String),
    ModifyInputtedWebsiteText(String),
    RemoveSelectedWebsite{ idx: usize }
}

pub type CA = CustomAction;
pub type Action = action::Action<CA, Message>;

#[derive(Debug)]
pub struct WebsitesTab {
    inputted_website_text: String,
    selected_websites: Vec<String>
}

impl WebsitesTab {
    pub fn new() -> Self {
        Self {
            inputted_website_text: String::new(),
            selected_websites: Vec::new()
        }
    }
    pub fn with_selected_websites(selected_websites: Vec<String>) -> Self {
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
                if self.selected_websites.contains(&website) {
                    return Action::none()
                }
                self.selected_websites.push(website);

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
        }
    }
}

impl WebsitesTab {
    pub fn view(&self) -> Element<'_, Message> {
        let website_selection = website_selection(&self.inputted_website_text);
        let display_selected_websites = removable_selected_websites_in_scrollable(&self.selected_websites);

        column![website_selection, display_selected_websites]
            .into()
    }   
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

fn removable_selected_websites_in_scrollable(selected_websites: &[String]) -> Element<'_, Message> {
    let header = iter::once(Element::from("Selected websites"));

    let selected_websites = selected_websites
        .iter()
        .enumerate()
        .map(|(i, selected_website)| {
            removable_selected_website(selected_website, i)
        });

    vertical_scrollable(header.chain(selected_websites))
        .into()
}

fn removable_selected_website(selected_website: &str, selected_websites_idx: usize) -> Element<'_, Message> {
    let custom_text = |str| {
        text(str)
            .size(*LENGTH_UNIT * 1.5)
            .align_y(Vertical::Center)
            .height(*LENGTH_UNIT * 2.0)
    };    
    let button = {
        let button_text = custom_text("Remove");

        button(button_text)
            .on_press_with(move || Message::RemoveSelectedWebsite { idx: selected_websites_idx})
            .padding(Padding::ZERO.horizontal(*LENGTH_UNIT / 2.0))
    };

    row![
        custom_text(selected_website), 
        Space::new().width(Length::Fill), 
        button
    ]
    .align_y(Vertical::Center)
    .spacing(*LENGTH_UNIT / 2.0)
    .padding(*LENGTH_UNIT / 2.0)
    .into()   
}

impl WebsitesTab {
    pub fn into_websites(self) -> Vec<String> {
        self.selected_websites
    }
}