mod guigroup;
mod group_editor;

use std::io::{ErrorKind, Result as IoResult};
use std::sync::{Arc, Mutex, OnceLock};

// Dependencies (alphabetical order)

use daemon::{unwrap_variant};
use daemon::group::{GroupId};
use daemon::ipc::{Notification, Request, Requester, Response, Subscriber};



use futures::future::{join_all, try_join};
use futures::stream::{unfold};

use iced::{
    self, Color, Element,
    Length::*,
    Task,
    alignment::Horizontal::*,
    widget::{Button, Column, Container, Row, Scrollable, Space, Text},
};

use serde::{Deserialize, Serialize};

use tokio::sync::{mpsc, oneshot};
use tokio::task;
use tokio::time::{Duration, sleep as tokio_sleep};

use tracing::{error};

use crate::{handle_modal_action, SCREEN_SIZE};
use crate::action::{self, Save};
use crate::utils::{TaskTuple};

use self::guigroup::{GUIGroup, SavedGUIGroup};
use self::group_editor::{GroupEditor};

const MAX_CONNECT_ATTEMPTS: usize = 6;
const NOT_BLOCKED: bool = false;

pub struct CustomAction {

}

pub type CA = CustomAction;
pub type Action = action::Action<CA, Message>;

#[derive(Clone)]
pub enum Message {
    Notification(Notification),
    NewGUIGroup,
    GroupEditor(group_editor::Message),
    GUIGroup(GroupId, guigroup::Message),
}

#[derive(Debug)]
pub enum Modal {
    GUIGroup(GroupId),
    GroupEditor(GroupEditor),
}

pub struct Block {
    modal: Option<Modal>,
    guigroups: Vec<GUIGroup>,
    request_job_tx: mpsc::Sender<RequestJob>,
}

impl Block {
    pub fn new() -> (Self, Task<Message>) {
        let guigroups = Vec::new();
        let (task, request_job_tx) = spawn_ipc_handles();

        Self::with(guigroups, request_job_tx).push_task(task)
    }
    pub async fn from_saved(saved: SavedBlock) -> (Self, Task<Message>) {
        let (task, request_job_tx) = spawn_ipc_handles();

        let guigroups = {
            let futs = saved.guigroups
                .into_iter()
                .map(|s| GUIGroup::from_saved(s, request_job_tx.clone()));

            join_all(futs).await
        };

        Self::with(guigroups, request_job_tx).push_task(task)
    }

    fn with(guigroups: Vec<GUIGroup>, request_job_tx: mpsc::Sender<RequestJob>) -> (Self, Task<Message>) {
        let task = Task::future(task::spawn_blocking(|| GroupEditor::cache()))
            .discard();

        let this = Self {
            modal: None,
            guigroups,
            request_job_tx
        };
        
        (this, task)
    }

    pub fn to_saved(&self) -> SavedBlock {
        let saved_guigroups = self.guigroups
            .iter()
            .map(GUIGroup::to_saved)
            .collect();

        SavedBlock {
            guigroups: saved_guigroups
        }
    }

    #[must_use]
    pub fn update(&mut self, message: Message) -> Action {
        match message {
            Message::Notification(notification) => self.handle_notification(notification),
            Message::NewGUIGroup => {
                let (group_editor, task) = GroupEditor::new()
                    .map_task(Message::GroupEditor);
                
                self.modal = Some(Modal::GroupEditor(group_editor));

                Action::none()
                    .open_modal()
                    .add_task(task)
            },
            Message::GroupEditor(msg) => {
                let group_editor = match &mut self.modal {
                    Some(Modal::GroupEditor(group_editor)) => group_editor,
                    _ => return Action::none()
                };

                let all_names = self.guigroups.iter().map(|g| g.name());

                let action = group_editor.update(msg, all_names);

                self.handle_group_editor_action(action)                
            }

            Message::GUIGroup(id, msg) => {
                let (guigroup, others) = split_selected_guigroup_with_id(&mut self.guigroups, id);
                let action = guigroup.update(msg, others, &self.request_job_tx);

                self.handle_guigroup_action(id, action)
            }
        }
    }

    fn handle_notification(&mut self, notification: Notification) -> Action {
        match notification {
            Notification::GroupBlockFinished(group) => {
                let id = group.id;
                
                let i = self.guigroups
                    .iter()
                    .position(|g| g.is_blocked() && g.id() == id)
                    .expect("There should always be a corresponding blocked group");

                let action = self.guigroups[i].on_group_block_finished();

                self.handle_guigroup_action(id, action)
            }
        }
    }

    fn handle_guigroup_action(&mut self, id: GroupId, mut action: guigroup::Action) -> Action {
        handle_modal_action(&mut self.modal, action.modal, || Modal::GUIGroup(id));

        match action.custom_opt.take() {
            None => action.with_custom(None),
            Some(guigroup::CA::Delete) => {
                let i = find_guigroup_i_with_id(&self.guigroups, id).unwrap();
                self.guigroups.remove(i);

                action.with_custom(None).save()
            }
        }
        .map_task(move |msg| Message::GUIGroup(id, msg))
    }

    fn handle_group_editor_action(&mut self, mut action: group_editor::Action) -> Action {
        match action.custom_opt.take() {
            None => action.with_custom(None),
            Some(group_editor::CA::Close) => {
                self.modal = None;

                action.with_custom(None).close_modal()
            }
            Some(group_editor::CA::Save) => {
                let group_editor = {
                    let modal = self.modal.take().unwrap();

                    unwrap_variant!(modal, Modal::GroupEditor(a) => a)
                };

                let guigroup = GUIGroup::from_new_guigroup(group_editor);

                self.guigroups.push(guigroup);

                action.with_custom(None).close_modal().save()
            }
        }
        .map_task(Message::GroupEditor)
    }
 
}

fn find_guigroup_i_with_id(guigroups: &[GUIGroup], id: GroupId) -> Option<usize> {
    guigroups.iter().position(|g| g.id() == id)
}

fn split_selected_guigroup_with_id<'a>(guigroups: &'a mut [GUIGroup], id: GroupId) -> (&'a mut GUIGroup, impl Iterator<Item = &'a GUIGroup>) {
    let i = find_guigroup_i_with_id(guigroups, id).unwrap();

    let (left, right) = guigroups.split_at_mut(i);
    let (mid, right) = right.split_first_mut().unwrap();

    let iter = [&*left, &*right]
        .into_iter()
        .flatten();

    (mid, iter)
}

async fn do_conn_action<C, T>(
    conn: &mut C,
    action: &mut (impl AsyncFnMut(&mut C) -> IoResult<T> + Send + 'static),
    new_conn_f: &mut impl AsyncFnMut() -> IoResult<C>
) -> T
{
    let mut attempt = 0;

    loop {
        attempt += 1;

        match action(conn).await {
            Ok(value) => break value,
            Err(err) => {
                if err.kind() != ErrorKind::ConnectionAborted {
                    error!(error = %err, attempt, "Unexpected error");
                } 

                if attempt == MAX_CONNECT_ATTEMPTS {
                    panic!("No daemon server available");
                }
                *conn = new_conn(new_conn_f).await;
            }
        }
    }    
}

async fn new_conn<C>(f: &mut impl AsyncFnMut() -> IoResult<C>) -> C {
    let mut attempt = 0;

    loop {
        attempt += 1;

        match f().await {
            Ok(conn) => return conn,
            Err(err) => {
                if err.kind() != ErrorKind::ConnectionAborted {
                    error!(error = %err, attempt, "Unexpected error");
                } 

                if attempt == MAX_CONNECT_ATTEMPTS {
                    panic!("No daemon server available");
                }       
                tokio_sleep(Duration::from_millis(500)).await;
            }
        }
    }
}


impl Block {
    pub fn view(&self, show_modal: bool) -> Element<'_, Message> {
        if show_modal {
            return self.modal();
        }
        let first_row = self.first_row();
        let guigroup_list = self.guigroup_list();

        let column = Column::with_children([first_row, guigroup_list])
            .width(Fill)
            .height(Fill)
            .align_x(Center)
            .spacing(20);

        column.into()
    }
    fn modal(&self) -> Element<'_, Message> {
        match &self.modal {
            Some(Modal::GUIGroup(id)) => {
                let i = find_guigroup_i_with_id(&self.guigroups, *id).unwrap();

                guigroup_element(&self.guigroups[i], true)
            }
            Some(Modal::GroupEditor(group_editor)) => group_editor
                .view(NOT_BLOCKED)
                .map(Message::GroupEditor),
            _ => unreachable!(),
        }
    }

    fn first_row(&self) -> Element<'_, Message> {
        let title = Container::new(Text::new("App Blocks").size(25))
            .center_x(FillPortion(3))
            .center_y(Fill);

        let new_guigroup_button = Container::new(
            Button::new(Text::new("New Group").size(15))
                .on_press(Message::NewGUIGroup),
        )
        .center_x(FillPortion(2))
        .center_y(Fill);

        let space = Space::new().width(FillPortion(8));

        let first_row = Container::new(Row::with_children([
            title.into(),
            space.into(),
            new_guigroup_button.into(),
        ]))
        .center_x(Fill)
        .center_y(SCREEN_SIZE.height / 14);

        first_row.into()
    }

    fn guigroup_list(&self) -> Element<'_, Message> {
        if self.guigroups.is_empty() {
            return Container::new(Text::new("No groups currently exist"))
                .center(Fill)
                .into();
        }

        let guigroups_element: Vec<_> = self
            .guigroups
            .iter()
            .map(|guigroup| guigroup_element(guigroup, false))
            .collect();

        let guigroup_list = Column::with_children(guigroups_element)
            .width(Fill)
            .align_x(Center)
            .spacing(10);

        Scrollable::new(guigroup_list).spacing(0).into()
    }
}

fn guigroup_element<'a>(
    guigroup: &'a guigroup::GUIGroup,
    show_modal: bool,
) -> Element<'a, Message> {
    let id = guigroup.id();

    guigroup
        .view(show_modal)
        .map(move |msg| Message::GUIGroup(id, msg))
}

fn notification_stream() -> Task<Message> {
    let mut new_subscriber_f = async || Subscriber::subscribe().await;
    let mut recv_notification_f = async |subscriber: &mut Subscriber| subscriber.recv_notification().await;

    let notification_message_stream = unfold(None, move |subscriber| async move {
        let mut subscriber = match subscriber {
            Some(s) => s,
            None => new_conn(&mut new_subscriber_f).await
        };

        let notification = do_conn_action(
            &mut subscriber,
            &mut recv_notification_f,
            &mut new_subscriber_f
        ).await;

        Some((Message::Notification(notification), Some(subscriber)))
    });

    Task::stream(notification_message_stream)
} 

type RequestJob = (Request, oneshot::Sender<Response>);

fn spawn_requester() -> mpsc::Sender<RequestJob> {
    let (request_tx, mut request_rx) = mpsc::channel::<RequestJob>(2);
    
    task::spawn(async move {
        let mut new_requester_f = async || Requester::new().await;
        let mut requester = new_conn(&mut new_requester_f).await;

        loop {
            let Some((request, reply_tx)) = request_rx.recv().await else {
                panic!("Request tx should never be dropped");
            };

            let mut request_f = async move |requester: &mut Requester| requester.request(&request).await;

            let response = do_conn_action(
                &mut requester, 
                &mut request_f,
                &mut new_requester_f
            ).await;

            reply_tx.send(response).unwrap();
        };
    });

    request_tx
}

fn spawn_ipc_handles() -> (Task<Message>, mpsc::Sender<RequestJob>) {
    let notification_stream = notification_stream();
    let request_job_tx = spawn_requester();

    (notification_stream, request_job_tx)
}

struct RequesterUnavailable;

#[derive(Serialize, Deserialize)]
pub struct SavedBlock {
    pub guigroups: Vec<SavedGUIGroup>,
}
