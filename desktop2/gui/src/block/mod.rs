mod guigroup;
mod group_editor;

use std::io::{ErrorKind, Result as IoResult};
use std::sync::{Arc, Mutex, OnceLock};

// Dependencies (alphabetical order)

use daemon::{
    AsId, BlockRuleKind, Subscriber, 
    Group, GroupConfig, GroupId, Notification, Request, 
    Requester, Response, unwrap_variant
};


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
use tokio::time::{Duration, sleep as tokio_sleep};

use tracing::{error};

use crate::{handle_modal_action, Route, SCREEN_SIZE};
use crate::action::{self, Save};

use self::guigroup::{GUIGroup, SavedGUIGroup};
use self::group_editor::{self as g_e, GroupEditor};

const MAX_CONNECT_ATTEMPTS: usize = 6;

pub struct CustomAction {

}

pub type CA = CustomAction;
pub type Action = action::Action<CA, Message>;

#[derive(Clone)]
pub enum Message {
    Notification(Notification),
    NewGUIGroup,
    GroupEditor(g_e::Message),
    GUIGroup(usize, guigroup::Message),
}

#[derive(Debug)]
pub enum Modal {
    GUIGroup(usize),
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

        Self::from_guigroups(guigroups)
    }
    pub async fn from_saved(saved: SavedBlock) -> (Self, Task<Message>) {
        let guigroups: Vec<GUIGroup> = {
            let guigroups_fut_iter = saved.guigroups
                .into_iter()
                .map(GUIGroup::from_saved);

            join_all(guigroups_fut_iter).await
        };

        Self::from_guigroups(guigroups)
    }

    fn from_guigroups(guigroups: Vec<GUIGroup>) -> (Self, Task<Message>) {
        let (task, request_job_tx) = spawn_ipc_handles();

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
            Message::Notification(notification) => {
                match notification {
                    Notification::GroupBlockFinished(group) => {
                        let group_id = group.id();
                        let targetable = group.into_config().targetable;
                        todo!()
                    }
                }
            }
            Message::NewGUIGroup => {
                let group_editor = GroupEditor::new();
                self.modal = Some(Modal::GroupEditor(group_editor));

                Action::none().open_modal()
            },
            Message::GroupEditor(msg) => {
                let group_editor = match &mut self.modal {
                    Some(Modal::GroupEditor(group_editor)) => group_editor,
                    other => panic!(
                        "Group editor has to be open in order for a message to emit from it. \
                        Modal: {other:?}"
                    )
                };

                let all_names = self.guigroups.iter().map(|g| g.name());

                let action = group_editor.update(msg, all_names);

                self.handle_g_e_action(action)                
            }

            Message::GUIGroup(i, msg) => {
                let (left, right) = self.guigroups.split_at_mut(i);
                let (mid, right) = right.split_first_mut().unwrap();

                let action = mid.update(msg, [&*left, &*right], &self.request_job_tx);

                self.handle_guigroup_action(i, action)
            }
        }
    }

    fn handle_guigroup_action(&mut self, i: usize, action: guigroup::Action) -> Action {
        handle_modal_action(&mut self.modal, action.modal, || Modal::GUIGroup(i));

        let mut action = action.map_task(move |msg| Message::GUIGroup(i, msg));

        match action.custom_opt.take() {
            None => action.with_custom(None),
            Some(guigroup::CA::Delete) => {
                self.guigroups.remove(i);

                action.with_custom(None).save()
            }
        }
    }

    fn handle_g_e_action(&mut self, mut action: g_e::Action) -> Action {
        match action.custom_opt.take() {
            None => action.with_custom(None),
            Some(g_e::CA::Close) => {
                self.modal = None;

                action.with_custom(None).close_modal()
            }
            Some(g_e::CA::Save) => {
                let group_editor = {
                    let modal = self.modal.take().unwrap();

                    unwrap_variant!(modal, Modal::GroupEditor => group_editor)
                };

                let guigroup = GUIGroup::from_new_guigroup(group_editor);

                self.guigroups.push(guigroup);

                action.with_custom(None).close_modal().save()
            }
        }
        .map_task(Message::GroupEditor)
    }
 
}



async fn conn_action<C, T>(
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
            Some(Modal::GUIGroup(i)) => {
                let i = *i;

                guigroup_element(&self.guigroups[i], i, true)
            }
            Some(Modal::GroupEditor(group_editor)) => group_editor
                .view()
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
            .enumerate()
            .map(|(i, guigroup)| guigroup_element(guigroup, i, false))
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
    i: usize,
    show_modal: bool,
) -> Element<'a, Message> {
    guigroup
        .view(show_modal)
        .map(move |msg| Message::GUIGroup(i, msg))
}

fn notification_stream() -> Task<Message> {
    let mut new_subscriber_f = async || Subscriber::subscribe().await;
    let mut recv_notification_f = async |subscriber: &mut Subscriber| subscriber.recv_notification().await;

    let notification_message_stream = unfold(None, move |subscriber| async move {
        let mut subscriber = match subscriber {
            Some(s) => s,
            None => new_conn(&mut new_subscriber_f).await
        };

        let notification = conn_action(
            &mut subscriber,
            &mut recv_notification_f,
            &mut new_subscriber_f
        ).await;

        Some((Message::Notification(notification), Some(subscriber)))
    });

    Task::stream(notification_message_stream)
} 

type RequestJob = (Request, oneshot::Sender<Response>);

fn spawn_requester() -> (Task<Message>, mpsc::Sender<RequestJob>) {
    let (request_tx, mut request_rx) = mpsc::channel::<RequestJob>(2);
    let mut new_requester_f = async || Requester::new().await;

    let task = Task::future(async move {
        let mut requester = new_conn(&mut new_requester_f).await;

        loop {
            let Some((request, reply_tx)) = request_rx.recv().await else {
                panic!("Request tx should never be dropped");
            };

            let mut request_f = async move |requester: &mut Requester| requester.request(&request).await;

            let response = conn_action(
                &mut requester, 
                &mut request_f,
                &mut new_requester_f
            ).await;

            reply_tx.send(response).unwrap();
        };
    })
    .discard();

    (task, request_tx)
}

fn spawn_ipc_handles() -> (Task<Message>, mpsc::Sender<RequestJob>) {
    let notification_stream = notification_stream();
    let (spawn_requester, request_job_tx) = spawn_requester();

    let task = Task::batch([notification_stream, spawn_requester]);

    (task, request_job_tx)
}

struct RequesterUnavailable;

#[derive(Serialize, Deserialize)]
pub struct SavedBlock {
    pub guigroups: Vec<SavedGUIGroup>,
}
