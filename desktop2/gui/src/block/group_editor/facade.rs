
// STD
use std::cmp::Ordering;
use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

// Dependencies
use bytes::Bytes;

use daemon::enum_visible_windows::{Exe};
use daemon::killer::{Targets};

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

use tokio::time::{Duration, sleep};

// Local

use crate::{Action as BaseAction, make_uninteractable};
use crate::utils::{LENGTH_UNIT, TaskTuple};

use super::tabs;
use self::tabs::apps_tab::{self, AppsTab};
use self::tabs::websites_tab::{self, WebsitesTab};


pub enum CustomAction {
    Close,
    Save,
}

pub type CA = CustomAction;
pub type Action = BaseAction<CA, Message>;

#[derive(Clone, Copy, Debug)]
enum UIError {
    EmptyName,
    GroupNameAlreadyExists,
    NoProcessSelected,
}

#[derive(Clone)]
pub enum Message {
    Close,
    Save,
    AppsTab(apps_tab::Message),
    WebsitesTab(websites_tab::Message),
    TabSelected(Tab),
    GroupNameInput(String),
    DisplayError(UIError),
    HideError,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Tab {
    #[default]
    Apps,
    Websites
}

#[derive(Debug)]
pub struct GroupEditor {
    group_name: String,
    selected_tab: Tab,
    apps_tab: AppsTab,
    websites_tab: WebsitesTab,
    error: Option<UIError>,
}

impl GroupEditor {
    pub fn new() -> (Self, Task<Message>) {
        let (apps_tab, task) = AppsTab::new().map_task(Message::AppsTab);

        let this = Self {
            group_name: String::new(),
            selected_tab: Tab::default(),
            apps_tab,
            websites_tab: WebsitesTab::new(),
            error: None
        };

        (this, task)
    }
    pub fn with(group_name: String, targets: Targets) -> (Self, Task<Message>) {
        let (apps_tab, task) = AppsTab::new_with_selected_exes(&targets.exes).map_task(Message::AppsTab);
        let websites_tab = WebsitesTab::with_selected_websites(targets.websites);

        let this = Self {
            group_name,
            selected_tab: Tab::default(),
            apps_tab,
            websites_tab,
            error: None
        };

        (this, task)
    }
    pub fn cache() {
        AppsTab::cache();
    }

    pub fn into_parts(self) -> (String, Vec<Arc<Path>>, Vec<Arc<str>>) {
        let group_name = self.group_name;
        let exes = self.apps_tab.into_exes();
        let websites = self.websites_tab.into_websites();

        (group_name, exes, websites)
    }
    // all_other_names are all group names except self
    #[must_use]
    pub fn update<'a>(
        &mut self,
        message: Message,
        mut all_other_names: impl Iterator<Item = &'a String>,
    ) -> Action {
        match message {
            Message::Close => Action::none_with_custom(CA::Close),
            Message::Save => {
                if self.group_name.is_empty() {
                    return handle_display_error(&mut self.error, UIError::EmptyName);
                }
                let name_already_exists = all_other_names.any(|name| *name == self.group_name);

                if name_already_exists {
                    return handle_display_error(&mut self.error, UIError::GroupNameAlreadyExists);
                }

                /*

                if self.selected_process_names.is_empty() {
                    return handle_display_error(&mut self.error, UIError::NoProcessSelected);
                }

                */

                Action::none_with_custom(CA::Save)
            }
            Message::AppsTab(apps_tab_msg) => {
                let _action = self.apps_tab.update(apps_tab_msg);

                Action::none()
            }
            Message::WebsitesTab(websites_tab_msg) => {
                let _action = self.websites_tab.update(websites_tab_msg);

                Action::none()
            }
            Message::TabSelected(selected_tab) => {
                self.selected_tab = selected_tab;

                Action::none()
            }
            Message::GroupNameInput(input) => {
                self.group_name = input;
                Action::none()
            }
            Message::DisplayError(ui_error) => {
                self.error = Some(ui_error);

                Action::none().add_task(error_task())
            }
            Message::HideError => {
                self.error = None;

                Action::none()
            }
        }
    }

    pub fn view(&self, is_group_blocked: bool) -> Element<'_, Message> {
        let group_name = self.group_name();
        let tab_selection = self.tab_selection();

        let tab_content = match self.selected_tab {
            Tab::Apps => self.apps_tab_content(is_group_blocked),
            Tab::Websites => self.websites_tab_content(is_group_blocked)
        };

        let centered_x = {
            let x_space = || space().width(Length::FillPortion(1));
            let content = column![group_name, tab_selection, tab_content]
                .width(Length::FillPortion(8));

            row![x_space(), content, x_space()]
        };

        let bottom = {
            let row = if let Some(e) = &self.error {
                row![error_text(e)]
            } else {
                row![]
            };

            let row = row
                .extend([self.close_button(), self.save_button(), Space::new().into()])
                .spacing(20);

            container(row)
                .align_right(Length::Fill)
                .align_y(Vertical::Center)
        };

        let content = column![
            centered_x.height(Length::FillPortion(6)),
            bottom.height(Length::FillPortion(1))
        ];

        content.into()
    }
    fn group_name(&self) -> Element<'_, Message> {
        let group_name_header = text("Group name")
            .size(*LENGTH_UNIT);

        let group_name_input = TextInput::new("Group name: ", &self.group_name)
            .on_input(Message::GroupNameInput)
            .width(Length::Fill);

        column![group_name_header, group_name_input].into()
    }

    fn tab_selection(&self) -> Element<'_, Message> {
        let current_selected_tab = self.selected_tab;

        let apps_tab_button = tab_button("Apps", Tab::Apps, current_selected_tab);
        let websites_tab_button = tab_button("Websites", Tab::Websites, current_selected_tab);

        row![apps_tab_button, websites_tab_button].into()
    }

    fn apps_tab_content(&self, is_group_blocked: bool) -> Element<'_, Message> {
        self.apps_tab.view(is_group_blocked).map(Message::AppsTab)
    }
    fn websites_tab_content(&self, is_group_blocked: bool) -> Element<'_, Message> {
        self.websites_tab.view(is_group_blocked).map(Message::WebsitesTab)
    }

    /*
    fn app_list(&self) -> Element<'_, Message> {
        let rows = self.all_processes
            .into_iter()
            .map(|process_info| {
                let selected_process_name_index = self.selected_process_names
                    .iter()
                    .position(|selected_pn| *selected_pn == process_info.name);

                let checkbox = {
                    let process_name = process_info.name.clone();

                    Checkbox::new(selected_process_name_index.is_some())
                        .on_toggle(move |toggled| match toggled {
                            true => Message::Select(process_name.clone()),
                            false => Message::Unselect{ idx: selected_process_name_index.unwrap() },
                        })
                };

                let text = Text::new(process_info.name.to_string());

                Row::with_children([
                    checkbox.into(), 
                    text.into(), 
                    process_info.logo.into()
                ])
                .align_y(Vertical::Center)
                .into()
            });

        let column = Column::with_children(rows);

        let scrollable = Scrollable::new(column)
            .spacing(0)
            .width(Length::Fill)
            .height(Length::Fill);

        scrollable.into()
    }
    */

    fn save_button(&self) -> Element<'_, Message> {
        let text = Text::new("Save");

        let save_button = Button::new(text).on_press(Message::Save);

        save_button.into()
    }

    fn close_button(&self) -> Element<'_, Message> {
        let text = Text::new("Close without saving");

        let close_button = Button::new(text).on_press(Message::Close);

        close_button.into()
    }
}

fn error_text(error: &UIError) -> Element<'_, Message> {
    let text_str = match error {
        UIError::EmptyName => "Name is empty; must enter a unique name",
        UIError::GroupNameAlreadyExists => "Name already is taken by another group",
        UIError::NoProcessSelected => "No selected apps",
    };

    text(text_str).color(Color::from_rgb(1.0, 0.0, 0.0)).into()
}

fn handle_display_error(current_error: &mut Option<UIError>, new_error: UIError) -> Action {
    *current_error = Some(new_error);

    return Action::none().add_task(error_task());
}

fn error_task() -> Task<Message> {
    let sleep = sleep(Duration::from_secs(3));

    Task::perform(sleep, move |_| Message::HideError)
}

fn tab_button<'a>(
    tab_name: &'static str,
    tab: Tab, 
    current_selected_tab: Tab, 
) -> Element<'a, Message> {
    let tab_button = Button::new(tab_name).on_press(Message::TabSelected(tab));
    let tab_is_selected_indicator = container(space())
        .height(*LENGTH_UNIT / 5.0)
        .style(move |_theme| {
            use container::Style;

            let is_tab_currently_selected = current_selected_tab == tab;

            let indicator = if is_tab_currently_selected {
                Color::WHITE
            } else {
                let mut transperent = Color::WHITE;
                let full_transperent = 1.0;
                // a field is transperency scale
                transperent.a = full_transperent;

                transperent
            };

            Style {
                background: Some(Background::Color(indicator)),
                ..Style::default()
            }
        });

    column![tab_button, tab_is_selected_indicator]
        .width(Length::Shrink)
        .into()
}


fn selected_removable_target_row<'a, M: Clone + 'a>(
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

fn row_text<M>(s: &str) -> Element<'_, M> {
    text(s)
        .size(*LENGTH_UNIT * 1.5)
        .align_y(Vertical::Center)
        .height(*LENGTH_UNIT * 2.0)
        .into()
}

fn row_button<'a, M: Clone + 'a>(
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

struct AddableTextInputRow<'a, M> {
    text_input: TextInput<'a, M>,
    add_button: Button<'a, M>, 
}

impl<'a, M> AddableTextInputRow<'a, M> 
where 
    M: Clone
{
    fn new_with(placeholder: &str, inputted_text: &str) -> Self {
        let text_input = TextInput::new(placeholder, inputted_text);
        let add_button = Button::new("Add"); 

        Self {
            text_input,
            add_button,
        }
    }
    fn set_on_input(self, on_input: impl Fn(String) -> M + 'a) -> Self {
        let text_input = self.text_input.on_input(on_input);

        Self {
            text_input,
            ..self
        }
    }
    fn set_on_add(self, on_add: impl Fn() -> M + 'a) -> Self {
        let add_button = self.add_button.on_press_with(on_add);

        Self {
            add_button,
            ..self
        }
    }
}

impl<'a, M> From<AddableTextInputRow<'a, M>> for Element<'a, M> 
where 
    M: Clone + 'a
{
    fn from(this: AddableTextInputRow<'a, M>) -> Self {
        row![this.text_input, this.add_button].into()
    }
} 

