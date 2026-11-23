
mod apps;

use std::path::{Path};
use std::sync::Arc;

use daemon::enum_visible_windows::{Exe};

use iced::{Color, Element, Length, Padding, Task};
use iced::alignment::{Vertical};
use iced::border::{Border, Radius};
use iced::widget::{button, column, container, row, scrollable, Space, Text, text, text_input};
use iced::widget::image::{Handle, Image};

use image::{RgbaImage, ImageFormat};

use crate::{action, make_uninteractable};
use crate::utils::{self, IsTabActive, LENGTH_UNIT, Pad};

use self::apps::{App, IncludableApp, IncludableApps, LoadedIcons, SelectedApp};

pub struct CustomAction {

}

pub type CA = CustomAction;
pub type Action = action::Action<CA, Message>;

#[derive(Clone, Debug)]
pub enum Message {
    TabSelected(AppListTab),
    AddInstalledApp(App),
    RemoveSelectedApp { idx: usize },
    ModifySearchText(String),
    RefreshApps,
    IconsLoaded(LoadedIcons),
}

#[derive(Debug)]
pub struct AppsTab {
    active_tab: AppListTab,
    selected_apps: Vec<SelectedApp>,
    includable_apps: IncludableApps,
    app_search_text: String,
    file_icon_placeholder: Handle
} 

impl AppsTab {
    pub fn new() -> (Self, Task<Message>) {
        Self::new_with_selected_exes(&[])
    }
    pub fn new_with_selected_exes(selected_exes: &[Arc<Path>]) -> (Self, Task<Message>) {
        let selected_apps: Vec<_> = selected_exes
            .iter()
            .map(|selected_exe| {
                SelectedApp::with_exe(selected_exe.clone())
            })
            .collect();

        let (includable_apps, task) = IncludableApps::get(&selected_apps);

        let file_icon_placeholder = file_icon_placeholder();

        let this = Self {
            active_tab: AppListTab::default(),
            selected_apps,
            includable_apps,
            app_search_text: String::new(),
            file_icon_placeholder
        };

        (this, task)
    }
    pub fn cache() {
        apps::cache_all();
    }
}

impl AppsTab {
    pub fn update(&mut self, message: Message) -> Action {
        match message {
            Message::TabSelected(tab) => {
                self.active_tab = tab;

                Action::none()
            },
            Message::AddInstalledApp(app) => {
                self.includable_apps.set_app_is_selected_flag(&app.exe, true);

                let selected_app = SelectedApp::from_app(app);

                self.selected_apps.push(selected_app);

                Action::none()
            },
            Message::RemoveSelectedApp { idx } => {
                let removed_app = self.selected_apps.remove(idx);
                self.includable_apps.set_app_is_selected_flag(removed_app.exe(), false);

                Action::none()
            }
            Message::ModifySearchText(search_text) => {
                self.app_search_text = search_text;

                Action::none()
            }
            Message::RefreshApps => {
                self.includable_apps.refresh();

                Action::none()
            }
            Message::IconsLoaded(icons) => {
                self.includable_apps.load_icons(icons);

                Action::none()
            }
        }
    }
}

impl AppsTab {
    pub fn view(&self, is_group_blocked: bool) -> Element<'_, Message> {
        let app_list_tab_selection_header = app_list_tab_selection_header(self.active_tab);

        let app_search_bar = app_search_bar(&self.app_search_text);

        let includable_apps_column = match self.active_tab {
            AppListTab::Installed => {
                let installed_apps = self.includable_apps.installed_apps();
                includable_apps_column(installed_apps, &self.file_icon_placeholder, &self.app_search_text)
            },
            AppListTab::Running => {
                let running_apps = self.includable_apps.running_apps();
                includable_apps_column(running_apps, &self.file_icon_placeholder, &self.app_search_text)
            },
        };

        let selected_apps = selected_apps(&self.selected_apps, is_group_blocked);

        column![
            app_list_tab_selection_header, 
            app_search_bar,
            includable_apps_column, 
            selected_apps
        ].into()
    }
}


fn app_list_tab_selection_header<'a>(current_selected_tab: AppListTab) -> Element<'a, Message> {
    let installed_tab_button = app_list_tab_button("Installed", AppListTab::Installed, current_selected_tab);
    let running_tab_button = app_list_tab_button("Running", AppListTab::Running, current_selected_tab);

    let fill_width_space = Space::new().width(Length::Fill);

    let refresh_apps_button = button("Refresh")
        .on_press(Message::RefreshApps)
        .padding(0);

    row![installed_tab_button, running_tab_button, fill_width_space, refresh_apps_button].into()
}

fn app_list_tab_button(tab_name: &str, tab: AppListTab, current_selected_tab: AppListTab) -> Element<'_, Message> {
    utils::tab_button2(
        |_| tab_name, 
        |button| button.padding(0), 
        current_selected_tab, 
        tab, 
        move || Message::TabSelected(tab)
    )
    .into()
}

fn app_search_bar(current_search_text: &str) -> Element<'_, Message> {
    const PLACEHOLDER: &str = "";

    text_input(PLACEHOLDER, current_search_text)
        .on_input(Message::ModifySearchText)
        .into()
}

fn includable_apps_column<'a>(
    includable_apps: &'a [IncludableApp], 
    file_icon_placeholder: &Handle,
    app_search_text: &str, 
) -> Element<'a, Message> 
{
    let includable_apps = includable_apps
        .iter()
        .filter_map(|includable_app| {
            if !includable_app.app.name.to_lowercase().contains(&app_search_text.to_lowercase()) {
                return None;
            }
            
            Some(display_includable_app(
                includable_app, file_icon_placeholder, "Add", || Message::AddInstalledApp(includable_app.app.clone())
            ))
        });

    scrollable(column(includable_apps))
        .spacing(0)
        .height(*LENGTH_UNIT * 25.0)
        .into()
}

fn display_includable_app<'a>(
    includable_app: &'a IncludableApp, 
    file_icon_placeholder: &Handle,
    button_text: &'a str, 
    on_add: impl Fn() -> Message + 'a, 
) -> Element<'a, Message> 
{
    let IncludableApp { ref app, is_selected } = *includable_app;

    const GROUP_NOT_BLOCKED: bool = false;

    let includable_app = display_selectable_app(
        app, file_icon_placeholder, button_text, on_add
    );

    if is_selected {
        make_uninteractable!(includable_app; Element<_>)
    } else {
        includable_app
    }
}

fn display_selectable_app<'a>(
    app: &'a App, 
    file_icon_placeholder: &Handle,
    button_text: &'a str, 
    on_press: impl Fn() -> Message + 'a, 
) -> Element<'a, Message> {
    let icon = icon(app.icon.as_ref(), file_icon_placeholder);

    let button = row_button(button_text, on_press);

    row![
        icon, 
        app_info(&app.name, &app.exe), 
        Space::new().width(Length::Fill), 
        button
    ]
    .align_y(Vertical::Center)
    .spacing(*LENGTH_UNIT / 2.0)
    .padding(*LENGTH_UNIT / 2.0)
    .into()
} 

fn app_info<'a>(app_name: &'a str, app_exe: &'a Path) -> Element<'a, Message> {
    column![
        app_name_text(app_name),
        app_exe_text(app_exe)
    ]
    .into()
}

fn file_icon_placeholder() -> Handle {
    let bytes = include_bytes!("file_icon_placeholder.webp");
    let image = image::load_from_memory_with_format(bytes, ImageFormat::WebP)
        .unwrap()
        .into_rgba8();

    utils::image_to_handle(image)
}

fn icon(icon: Option<&Handle>, file_icon_placeholder: &Handle) -> Image {
    let icon = match icon {
        Some(icon) => icon,
        None => file_icon_placeholder,
    };

    Image::new(icon)
}

fn row_text(s: &str) -> Element<'_, Message> {
    text(s)
        .size(*LENGTH_UNIT * 1.5)
        .align_y(Vertical::Center)
        .height(*LENGTH_UNIT * 2.0)
        .into()
}

fn app_exe_text(app_exe: &Path) -> Element<'_, Message> {
    let app_exe = app_exe.to_string_lossy();
    text(app_exe)
        .size(*LENGTH_UNIT)
        .align_y(Vertical::Center)
        .into()
}

fn app_name_text(app_name: &str) -> Element<'_, Message> {
    text(app_name)
        .size(*LENGTH_UNIT * 1.5)
        .align_y(Vertical::Center)
        .height(*LENGTH_UNIT * 2.0)
        .into()   
}

fn row_button<'a>(button_text: &'a str, on_press: impl Fn() -> Message + 'a) -> Element<'a, Message> {
    let button_text = row_text(button_text);

    button(button_text)
        .on_press_with(on_press)
        .padding(Padding::ZERO.horizontal(*LENGTH_UNIT / 2.0))
        .into()
}

fn display_selectable_text<'a>(
    text: &'a str, button_str: &'a str, on_press: impl Fn() -> Message + 'a
) -> Element<'a , Message> {
    let custom_text = |str| {
        Text::new(str)
            .size(*LENGTH_UNIT * 1.5)
            .align_y(Vertical::Center)
            .height(*LENGTH_UNIT * 2.0)
    };

    let button = {
        let button_text = custom_text(button_str);

        button(button_text)
            .on_press_with(on_press)
            .padding(Padding::ZERO.horizontal(*LENGTH_UNIT / 2.0))
    };

    row![
        custom_text(text), 
        Space::new().width(Length::Fill), 
        button
    ]
    .align_y(Vertical::Center)
    .spacing(*LENGTH_UNIT / 2.0)
    .padding(*LENGTH_UNIT / 2.0)
    .into()    
}

fn selected_apps<'a>(selected_apps: &'a [SelectedApp], is_group_blocked: bool) -> Element<'a, Message> {
    let selected_apps = selected_apps
        .iter()
        .enumerate()
        .map(|(i, app)| selected_removable_app_row(app, i, is_group_blocked));

    let selected_apps = scrollable(column(selected_apps))
        .spacing(0);

    let selected_apps = column!["Selected Apps", selected_apps]
        .width(Length::Fill);

    container(selected_apps)
        .padding(*LENGTH_UNIT)
        .into()
}


fn selected_removable_app_row<'a>(
    app: &'a SelectedApp, 
    app_i: usize, 
    is_group_blocked: bool
) -> Element<'a, Message> 
{
    let icon_image = Image::new(app.icon());     
    let app_info = app_info(app.name(), app.exe());
    let remove_button = remove_button(app_i, is_group_blocked);

    row![
        icon_image, 
        app_info, 
        Space::new().width(Length::Fill), 
        remove_button
    ]
    .align_y(Vertical::Center)
    .spacing(*LENGTH_UNIT / 2.0)
    .padding(*LENGTH_UNIT / 2.0)
    .into()    
}

fn remove_button(app_i: usize, is_group_blocked: bool) -> Element<'static, Message> {
    let on_remove = move || Message::RemoveSelectedApp { idx: app_i };

    let remove_text = row_text("Remove");

    let button = button(remove_text)
        .on_press_with(on_remove)
        .padding(Padding::ZERO.horizontal(*LENGTH_UNIT / 2.0))
        .into();

    if is_group_blocked {
        make_uninteractable!(button; Element<_>)
    } else {
        button
    }
}

fn with_border<'a>(element: impl Into<Element<'a, Message>>) -> Element<'a, Message> {
    let element = container(element)
        .style(|_theme| {
            use container::Style;
            const BORDER_COLOR: Color = Color::from_rgba(0.5, 0.5, 0.5, 0.5);

            let border = Border {
                color: BORDER_COLOR,
                width: 1.0,
                radius: Radius::new(0)
            };

            Style {
                border,
                ..Style::default()
            }
        })
        .padding(*LENGTH_UNIT);
    
    container(element)
        .padding(*LENGTH_UNIT)
        .into()
}

impl AppsTab {
    pub fn into_exes(self) -> Vec<Arc<Path>> {
        self.selected_apps
            .into_iter()
            .map(|selected_app| selected_app.into_exe())
            .collect()
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum AppListTab {
    #[default]
    Installed,
    Running,
}

