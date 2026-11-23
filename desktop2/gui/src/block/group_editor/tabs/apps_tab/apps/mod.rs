cfg_select! {
    windows => {
        mod windows;

        use windows as platform;
    }
}

mod cache;

use std::borrow::{Borrow};
use std::collections::{HashMap};
use std::io::{self};
use std::path::{Path, PathBuf};
use std::sync::{Arc};

use async_scoped::{TokioScope};

use bytes::Bytes;

use iced::{Task};
use iced::widget::image::{Handle};

use image::{RgbaImage};

use tokio::runtime::{Handle as RuntimeHandle};
use tokio::task::{self, JoinHandle};

use tracing::{debug, error, info};

use utils::anyhow_ext::{self};

use self::cache::{Cache};
use self::platform::{InstalledAppKey};

use super::{Message};

#[derive(Debug)]
pub struct IncludableApps {
    apps: Vec<IncludableApp>,
    installed_apps_len: usize
}

impl IncludableApps {
    fn from(apps: Vec<IncludableApp>, installed_apps_len: usize) -> Self {
        Self {
            apps,
            installed_apps_len
        }
    }
    pub fn get(selected_apps: &[SelectedApp]) -> (Self, Task<Message>) {
        let (mut apps, task) = installed_apps();

        apps.sort_by(|a, b| daemon::ordering_by_alphabetical(&a.name, &b.name));
        let installed_apps_len = apps.len();
        
        platform::list_running_apps(&mut apps, installed_apps_len);
        apps[installed_apps_len..].sort_by(|a, b| daemon::ordering_by_alphabetical(&a.name, &b.name));

        let mut includable_apps: Vec<_> = apps
            .into_iter()
            .map(|app| {
                let app = App::from(app.name, app.exe, None);

                IncludableApp::new_with(app)
            })
            .collect();


        let mut remaining_exes = Vec::new();

        for selected_app in selected_apps {
            if let Some(app) = includable_apps
                .iter_mut()
                .find(|app| app.app.exe == selected_app.exe)
            {
                app.app.icon = Some(selected_app.icon.clone());
            }
        }

        let apps_with_icon_len = installed_apps_len.min(10);

        get_file_icons(&mut includable_apps[..apps_with_icon_len]);

        for app in &includable_apps[apps_with_icon_len..] {
            if app.app.icon.is_none() {
                remaining_exes.push(app.app.exe.clone())
            }
        }
        
        let task = load_icons_task(remaining_exes).chain(task);

        let this = Self {
            apps: includable_apps,
            installed_apps_len
        };

        (this, task)
    }
    pub fn as_includable_app_slice_mut(&mut self) -> &mut [IncludableApp] {
        &mut self.apps
    }
    pub fn installed_apps(&self) -> &[IncludableApp] {
        &self.apps[..self.installed_apps_len]
    }
    pub fn installed_apps_mut(&mut self) -> &mut [IncludableApp] {
        &mut self.apps[..self.installed_apps_len]
    }
    pub fn running_apps(&self) -> &[IncludableApp] {
        &self.apps[self.installed_apps_len..]
    }
    pub fn running_apps_mut(&mut self) -> &mut [IncludableApp] {
        &mut self.apps[self.installed_apps_len..]
    }

    pub fn set_app_is_selected_flag(&mut self, exe: &Path, flag: bool){ 
        self.on_find_app_with_exe(exe, |includable_app| includable_app.is_selected = flag);
    }
    pub fn on_find_app_with_exe(&mut self, exe: &Path, mut f: impl FnMut(&mut IncludableApp)) {
        let mut on_find_app_in_slice = |includable_apps: &mut [IncludableApp]| {
            let includable_app_opt = includable_apps
                .iter_mut()
                .find(|includable_app| *includable_app.app.exe == *exe);

            if let Some(includable_app) = includable_app_opt {
                f(includable_app);
            }
        };
        on_find_app_in_slice(self.running_apps_mut());
        on_find_app_in_slice(self.installed_apps_mut());
    }
    pub fn load_icons(&mut self, icons: LoadedIcons) {
        let icons = icons.icons;

        for app in &mut self.apps {
            let app = &mut app.app;

            if app.icon.is_some() {
                continue;
            }

            if let Some(icon) = icons.get(&app.exe) {
                app.icon = Some(icon.clone());
            }
        }
    }
    pub fn refresh(&mut self) {
        todo!()
    }
}

pub fn purge_cache() {

}

pub fn cache_all() {
    let mut apps_with_keys: Vec<(App2, PathBuf)> = Vec::new();

    let mut on_installed_app_key = |installed_app_key: InstalledAppKey<&Path>| {
        let app = installed_app_key.get_app();
        app_and_then(app, |app| {
            let apps = apps_with_keys
                .iter()
                .map(|app_with_key| &app_with_key.0);
            if !app_already_exists(&app, apps) {
                apps_with_keys.push((app, installed_app_key.to_owned().into_inner()));
            }
        });
    };

    platform::list_installed_apps(&mut on_installed_app_key);

    let apps_with_keys_ref = apps_with_keys.iter().map(|(app, key)| (app, key));

    if let Err(err) = cache::apps::cache_apps(apps_with_keys_ref) {
        error!(?err);
    }

    for (app, _) in &apps_with_keys {
        let icon = platform::fetch_icon_in_bytes(&app.exe).unwrap();

        cache::images::cache_image(&icon, &app.exe).unwrap()
    }
}

fn installed_apps() -> (Vec<App2>, Task<Message>) {
    let mut apps: Vec<App2> = Vec::new();
    let mut get_app_tasks = Vec::new();

    let mut on_installed_app_key = |installed_app_key: InstalledAppKey<&Path>| 
    {
        let installed_app_key = installed_app_key.to_owned();
        let get_app_task = task::spawn_blocking(move || {
            (get_app(installed_app_key.to_ref()), installed_app_key)
        });
        get_app_tasks.push(get_app_task);
    };

    platform::list_installed_apps(&mut on_installed_app_key);

    let runtime_handle = RuntimeHandle::current();

    let apps_and_keys: Vec<_> = get_app_tasks
        .into_iter()
        .filter_map(|get_app_task| {
            let (app, key) = runtime_handle.block_on(get_app_task).unwrap();
            app_and_then(app, |app| {
                push_app_if_unique(&app, &mut apps);
                (app, key.into_inner())
            })
        })
        .collect();
    
    let cache_task = Task::future(
        task::spawn_blocking(move || {
            if let Err(err) = cache::apps::cache_apps(apps_and_keys) {
                error!(?err);
            }
        })
    )
    .discard();


    (apps, cache_task)
}

fn app_and_then<T>(app: io::Result<Option<App2>>, f: impl FnOnce(App2) -> T) -> Option<T> {
    match app {
        Ok(Some(app)) => {
            Some(f(app))
        }
        Ok(None) => None,
        Err(err) => {
            error!(?err);
            None
        }           
    }       
}

fn get_app(installed_app_key: InstalledAppKey<impl AsRef<Path>>) -> io::Result<Option<App2>> {
    match cache::apps::get_cached_app(installed_app_key.as_path()) {
        Ok(Cache::Hit(app)) => Ok(Some(app)),
        Ok(Cache::NoHit) => installed_app_key.get_app(),
        Err(err) => {
            error!(?err);

            installed_app_key.get_app()
        }
    }
}

fn push_app(app: io::Result<Option<App2>>, apps: &mut Vec<App2>) {
    match app {
        Ok(Some(app)) => {
            push_app_if_unique(app, apps);
        }
        Ok(None) => (),
        Err(err) => {
            error!(?err)
        }
    }
}

fn push_get_app_task(
    installed_app_key: platform::InstalledAppKey<&Path>, 
    get_app_tasks: &mut Vec<JoinHandle<(io::Result<Option<App2>>, InstalledAppKey<PathBuf>)>>
) {
    let installed_app_key = installed_app_key.to_owned();
    let jh = task::spawn_blocking(move || (installed_app_key.get_app(), installed_app_key));
    get_app_tasks.push(jh);
}


fn push_app_if_unique<A>(new_app: A, apps: &mut Vec<App2>) 
where 
    A: Borrow<App2> + Into<App2> 
{
    let new_app_ref = new_app.borrow();
    if !app_already_exists(new_app_ref, &*apps){
        apps.push(new_app.into());
    }
}



fn app_already_exists<'a>(app: &App2, apps: impl IntoIterator<Item = &'a App2>) -> bool {
    apps
        .into_iter()
        .any(|a| a.exe == app.exe)
}


fn load_icons_task(exes: Vec<Arc<Path>>) -> Task<Message> {
    Task::future(async move {
        let loaded_icons = task::spawn_blocking(|| {
            let icons = exes
                .into_iter()
                .map(|exe| {
                    let icon = get_file_icon(&exe);

                    (exe, icon)
                })
                .collect();

            LoadedIcons { icons }
        })
        .await
        .unwrap();

        Message::IconsLoaded(loaded_icons)
    })
}

fn get_file_icons(includable_apps: &mut [IncludableApp]) {
    let get_file_icon_tasks: Vec<_> = includable_apps
        .iter_mut()
        .enumerate()
        .filter_map(|(i, includable_app)| {
            if includable_app.app.icon.is_some() {
                return None;
            }
            let exe = includable_app.app.exe.clone();

            Some((i, task::spawn_blocking(|| get_file_icon(exe))))
        })
        .collect();

    let runtime_handle = RuntimeHandle::current();

    for (i, get_file_icon_task) in get_file_icon_tasks {
        let icon = runtime_handle.block_on(get_file_icon_task).unwrap();
        includable_apps[i].app.icon = Some(icon);
    }    
}

fn get_file_icon(path: impl AsRef<Path>) -> Handle {
    match cache::images::get_cached_image(&path) {
        Ok(Cache::Hit(icon)) => icon,
        Ok(Cache::NoHit) => get_icon_and_cache(&path),
        Err(err) => {
            error!(?err);

            get_icon_and_cache(&path)
        }
    } 
}

fn get_icon_and_cache(path: impl AsRef<Path>) -> Handle {
    let icon = platform::fetch_icon_in_bytes(&path).unwrap();

    if let Err(err) = cache::images::cache_image(&icon, &path) {
        error!(?err);
    }
    
    image_to_handle(icon)
}

fn image_to_handle(image: RgbaImage) -> Handle {
    let (width, height) = image.dimensions();
    let bytes = Bytes::from(image.into_vec());
    Handle::from_rgba(width, height, bytes)   
}

#[derive(Clone, Debug)]
pub struct LoadedIcons {
    icons: HashMap<Arc<Path>, Handle>
}

#[derive(Debug)]
pub(super) struct IncludableApp {
    pub app: App,
    pub is_selected: bool,
}

impl IncludableApp {
    pub fn new_with(app: App) -> Self {
        Self {
            app,
            is_selected: false
        }
    }
}


#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub name: Arc<str>,
    pub exe: Arc<Path>,
    pub icon: Option<Handle>
}

impl App {
    // The returned app.icon will be Some
    pub fn with_exe(exe: Arc<Path>) -> Self {
        let name = platform::get_file_elegant_name(&exe)
            .expect("Path resolves to a file")
            .into();

        let icon = get_file_icon(&exe);

        Self::from(name, exe, Some(icon))
    }
    pub fn from(name: Arc<str>, exe: Arc<Path>, icon: Option<Handle>) -> Self {
        Self {
            name,
            exe,
            icon
        }
    }
}

#[derive(Debug, Clone)]
struct App2 {
    name: Arc<str>,
    exe: Arc<Path>
}

impl App2 {
    fn from(name: Arc<str>, exe: Arc<Path>) -> Self {
        Self {
            name,
            exe
        }
    }
}

impl From<&App2> for App2 {
    fn from(value: &App2) -> Self {
        value.clone()
    }
}

#[derive(Clone, Debug)]
pub struct SelectedApp {
    name: Arc<str>,
    exe: Arc<Path>,
    icon: Handle
}

impl SelectedApp {
    pub fn from_app(app: App) -> Self {
        let icon = unwrap_icon_or_get(app.icon, &app.exe);

        Self {
            name: app.name,
            exe: app.exe,
            icon
        }
    }
    pub fn with_exe(exe: Arc<Path>) -> Self {
        let name = platform::get_file_elegant_name(&exe)
            .expect("Path resolves to a file")
            .into();

        let icon = get_file_icon(&exe);

        Self {
            name,
            exe,
            icon
        }        
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn exe(&self) -> &Path {
        &self.exe
    }
    pub fn icon(&self) -> &Handle {
        &self.icon
    }
    pub fn into_exe(self) -> Arc<Path> {
        self.exe
    }
}

fn unwrap_icon_or_get(icon: Option<Handle>, exe: impl AsRef<Path>) -> Handle {
    icon.unwrap_or_else(|| get_file_icon(exe))
}