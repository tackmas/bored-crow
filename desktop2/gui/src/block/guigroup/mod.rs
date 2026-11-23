mod block_config;

use std::mem::{self};
use std::path::{PathBuf};
use std::sync::Arc;

// Dependencies

use futures::stream;

use iced::{
    self, Color, Element,
    Length::*,
    Size, Task,
    alignment::Horizontal::*,
    widget::{
        Button, Column, Container, Responsive, Row, Scrollable, Space, Stack, Text, container,
    },
};

use serde::{Deserialize, Serialize};

use tokio::sync::{mpsc, oneshot};

use daemon::{unwrap_variant};
use daemon::block_config::{BlockRuleKind};
use daemon::group::{Group, GroupId};
use daemon::ipc::{GroupInfo, Request, RequestError, Response, Subscriber};
use daemon::killer::{Targets};


use tracing::{warn};

use crate::{Route};
use crate::action::{self, Save};
use crate::utils::{button_with_text, SCREEN_SIZE, TaskTuple};

use self::block_config::{BlockConfig, SavedBlockConfig};

use super::RequestJob;
use super::group_editor::{self as g_e, GroupEditor};

use block_config as b_c;

pub enum CustomAction {
    Delete,
}


pub type CA = CustomAction;
pub type Action = action::Action<CA, Message>;

#[derive(Clone)]
pub enum Message {
    Delete,
    EditGUIGroup,
    GroupEditor(g_e::Message),
    BlockConfig(b_c::Message),
    OpenBlockConfig,
    Blocked,
    UnblockClicked,
    UnblockRes(Result<Group, RequestError>),
}

pub struct GUIGroup {
    id: GroupId,
    modal: Option<Modal>,
    name: String,
    targets: Targets,
    is_blocked: bool,
    block_config: BlockConfig,
}

pub enum Modal {
    EditGUIGroup(GroupEditor),
    BlockConfig,
}


impl GUIGroup {
    pub fn from_new_guigroup(new_guigroup: GroupEditor) -> Self {
        let id = GroupId::new_unique_id();

        let (group_name, selected_exes, selected_websites) = new_guigroup.into_parts();

        let targets = Targets { 
            exes: selected_exes, 
            websites: selected_websites 
        };

        Self {
            id,
            name: group_name,
            modal: None,
            targets,
            is_blocked: false,
            block_config: b_c::BlockConfig::new()
        }
    }

    pub async fn from_saved(saved: SavedGUIGroup, request_job_tx: mpsc::Sender<RequestJob>) -> Self {

        let Response::QueryGroupInfo(group_info) = 
            send_request_job(request_job_tx, Request::QueryGroupInfo(saved.id)).await
        else {
            panic!("wrong response");
        };

        let is_blocked = match group_info {
            GroupInfo::NotBlocked => false,
            GroupInfo::Blocked { is_locked } => true 
        };

        let block_config = BlockConfig::from_saved(saved.block_config);

        Self {
            id: saved.id,
            modal: None,
            name: saved.name,
            targets: saved.targets,
            is_blocked,
            block_config
        }
    }
    pub fn to_saved(&self) -> SavedGUIGroup {
        SavedGUIGroup {
            id: self.id,
            name: self.name.clone(),
            targets: self.targets.clone(),
            block_config: self.block_config.to_saved()
        }
    }
}


impl GUIGroup {
    // all_guigroups are two slices that contains every GUIGroup, except self
    // This is to avoid having a mutable and immutable reference to self.
    #[must_use]
    pub fn update<'a>(
        &mut self, 
        msg: Message, 
        others: impl IntoIterator<Item = &'a GUIGroup>, 
        request_job_tx: &mpsc::Sender<RequestJob>
    ) -> Action 
    {
        match msg {
            Message::Delete => {
                if self.is_blocked {
                    return Action::none();
                }

                Action::none_with_custom(CustomAction::Delete)
            }
            Message::EditGUIGroup => {
                let (group_editor, task) = GroupEditor::with(self.name.clone(), self.targets.clone())
                    .map_task(Message::GroupEditor);

                self.modal = Some(Modal::EditGUIGroup(group_editor));

                Action::none()
                    .open_modal()
                    .add_task(task)                
            }
            Message::GroupEditor(msg) => {
                let Some(Modal::EditGUIGroup(edit_guigroup)) = &mut self.modal else {
                    unreachable!()
                };

                let other_names = others
                    .into_iter()
                    .map(|g| &g.name);

                let action = edit_guigroup.update(msg, other_names);

                self.handle_group_editor_action(action)               
            }
            Message::BlockConfig(msg) => {
                let action = self.block_config.update(msg);

                self.handle_block_config_action(request_job_tx, action)
            }
            Message::OpenBlockConfig => {
                self.modal = Some(Modal::BlockConfig);

                Action::none().open_modal()
            }
            Message::Blocked => {
                self.is_blocked = true;
                self.modal = None;

                Action::none()
                    .close_modal()
                    .save()
            }
            Message::UnblockClicked => {
                debug_assert!(self.is_blocked, "This message should not be able to be produced otherwise");

                let unblock_task = send_request_job_task(
                    request_job_tx.clone(), 
                    Request::UnblockGroup(self.id), 
                    |response| {
                        match response {
                            Response::UnblockGroup(res) => Message::UnblockRes(res),
                            other => panic!("Wrong response: {other:?}")
                        }
                    }
                );

                Action::none()
                    .add_task(unblock_task)
            }
            Message::UnblockRes(res) => {
                let action = Action::none();

                match res {
                    Ok(_) => {
                        self.is_blocked = false;

                        action.save()
                    },
                    Err(RequestError::GroupNotFound(_group_id)) => {
                        unreachable!(
                            "Should never be reachable since we unblocked with the group id recieved \
                            from blocking"
                        )
                    }
                    Err(RequestError::GroupIsLocked(_group_id)) => {
                        action
                    }
                    _ => unreachable!() 
                }
            }
        }
    }
    pub(super) fn on_group_block_finished(&mut self) -> Action {
        self.is_blocked = false;

        Action::none()
            .save()
            
    }
    fn handle_block_config_action(
        &mut self, 
        request_job_tx: &mpsc::Sender<RequestJob>,
        action: block_config::Action
    ) -> Action 
    {
        let mut action = action.map_task(Message::BlockConfig);

        match action.custom_opt.take() {
            None => action.with_custom(None),
            Some(block_config::CA::Close) => {
                self.modal = None;

                action.with_custom(None).close_modal()
            }
            Some(block_config::CA::Block(block_rule_kind)) => {
                // We don't set `self.modal` to `None` yet,
                // but when we get `Message::Blocked(..)` so the modal
                // only closes when the block request is complete

                let task = {
                    let group = Group {
                        id: self.id,
                        targets: self.targets.clone(),
                        block_rule_kind
                    };

                    let msg_from_response_f = |response| match response {
                        Response::BlockGroup(Ok(())) => Message::Blocked,
                        Response::BlockGroup(Err(RequestError::GroupIdInUse(_))) => panic!(
                            "Block Config can only be opened when the group is unblocked"
                        ),
                        _ => panic!("Other responses does not exist")
                    };

                    send_request_job_task(
                        request_job_tx.clone(), 
                        Request::BlockGroup(group),
                        msg_from_response_f
                    )
                };
                    
                action
                    .with_custom(None)
                    .add_task(task)
            }
        }
    }

    fn handle_group_editor_action(&mut self, mut action: g_e::Action) -> Action {
        match action.custom_opt.take() {
            None => action.with_custom(None),
            Some(g_e::CA::Close) => {
                self.modal = None;

                action.with_custom(None).close_modal()
            }
            Some(g_e::CA::Save) => {
                let modal = self.modal
                    .take()
                    .expect(
                        "self.modal must be Some(Modal::EditSelf(ManageGroup)) \
                        if this function is called since the action is from ManageGroup::update(&mut self)"
                    );

                let group_editor = unwrap_variant!(modal, Modal::EditGUIGroup(a) => a);

                let (group_name, selected_exes, selected_websites) = group_editor.into_parts();

                let targets = Targets {
                    exes: selected_exes,
                    websites: selected_websites
                };

                self.name = group_name;
                self.targets = targets;

                action.with_custom(None).close_modal().save()
            }
        }
        .map_task(Message::GroupEditor)
    }
}

fn send_request_job_task(
    request_job_tx: mpsc::Sender<RequestJob>, 
    request: Request,
    msg_from_response_f: impl FnOnce(Response) -> Message + Send + 'static
) -> Task<Message> {
    Task::future(async move {
        let response = send_request_job(request_job_tx, request).await;

        msg_from_response_f(response)
    })
}

async fn send_request_job(request_job_tx: mpsc::Sender<RequestJob>, request: Request) -> Response {
    let (reply_tx, reply_rx) = oneshot::channel();
    println!("a");

    request_job_tx.send((request, reply_tx)).await.unwrap();

    println!("b");

    let a = reply_rx.await.unwrap();

    println!("c");

    a

}

// View
impl GUIGroup {
    pub fn view(&self, show_modal: bool) -> Element<'_, Message> {
        if show_modal {
            return self.modal();
        }

        self.guigroups_element()
    }

    // This function should only be called if self.modal is Some(...)
    fn modal(&self) -> Element<'_, Message> {
        let modal = self.modal.as_ref().unwrap(); 

        match modal {
            Modal::EditGUIGroup(edit_guigroup) => edit_guigroup
                .view(self.is_blocked)
                .map(Message::GroupEditor),
            Modal::BlockConfig => self.block_config.view().map(Message::BlockConfig)
        }
    }

    fn guigroups_element(&self) -> Element<'_, Message> {
        Responsive::new(|size| {
            let left_empty_space = Space::new().width(size.width / 12.0);

            let guigroup_name_text = Text::new(&self.name)
                .size(20)
                .align_x(Left)
                .width(Fill)
                .color(Color::WHITE);

            let row = Row::with_children([
                left_empty_space.into(),
                guigroup_name_text.into(),
                self.guigroup_buttons(),
            ])
            .height(Fill);

            Container::new(row)
                .width(size.width / 1.2)
                .height(SCREEN_SIZE.height / 10)
                .style(|_| container::background(Color::from_rgb(0.0, 0.0, 0.0)))
                .into()
        })
        .into()
    }

    fn guigroup_buttons(&self) -> Element<'_, Message> {
        let buttons_row = Row::with_children([
            self.delete_guigroup_button(),
            self.edit_guigroup_button(),
            self.block_guigroup_button(),
        ])
        .spacing(20);

        buttons_row.into()
    }

    fn delete_guigroup_button(&self) -> Element<'_, Message> {
        let text = Text::new("Delete").size(20);

        let button = Button::new(text).on_press(Message::Delete);

        button.into()
    }

    fn edit_guigroup_button(&self) -> Element<'_, Message> {
        let text = Text::new("Edit").size(20);

        let button = Button::new(text).on_press(Message::EditGUIGroup);

        button.into()
    }

    fn block_guigroup_button(&self) -> Element<'_, Message> {
        let (text_str, message) = if self.is_blocked {
            ("Unblock", Message::UnblockClicked)
        } else {
            ("Block", Message::OpenBlockConfig)
        };
        
        let text = Text::new(text_str).align_x(Right).size(20);

        let button = Button::new(text).on_press(message);

        button.into()
    }
}

// Arbitrary functions
impl GUIGroup {
    pub fn name(&self) -> &String {
        &self.name
    }
    pub fn id(&self) -> GroupId {
        self.id
    } 
    pub fn is_blocked(&self) -> bool {
        self.is_blocked
    }

}


#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SavedGUIGroup {
    id: GroupId,
    name: String,
    targets: Targets,
    block_config: SavedBlockConfig
}

