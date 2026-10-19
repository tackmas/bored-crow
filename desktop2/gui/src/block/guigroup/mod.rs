mod block_config;

use std::mem::{self};
use std::path::{PathBuf};
use std::sync::Arc;

// Dependencies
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

use daemon::{
    BlockRuleKind, Group as DaemonGroup, GroupConfig, GroupId, Request, RequestError, Response,
    Targetable, unwrap_variant
};

use tracing::{warn};

use crate::{Route};
use crate::action::{self, Save};
use crate::utils::{button_with_text, SCREEN_SIZE};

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
    PendingBlockSaved,
    Blocked,
    UnblockClicked,
    UnblockRes(Result<DaemonGroup, RequestError>)
}

pub struct GUIGroup {
    modal: Option<Modal>,
    name: String,
    group: Group,
    block_config: BlockConfig,
}

pub enum Modal {
    EditGUIGroup(GroupEditor),
    BlockConfig,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
enum Group {
    None,
    PendingBlock(DaemonGroup),
    Blocked(DaemonGroup),
    Unblocked(Targetable)
}

impl GUIGroup {
    pub fn from_new_guigroup(new_guigroup: GroupEditor) -> Self {
        let (group_name, selected_exe_paths, selected_websites) = new_guigroup.into_parts();

        let exes = selected_exe_paths
            .into_iter()
            .map(|exe| PathBuf::from(exe.as_ref()))
            .collect();

        let group = Group::Unblocked(Targetable { 
            exes, 
            websites: selected_websites 
        });

        Self {
            name: group_name,
            modal: None,
            group,
            block_config: b_c::BlockConfig::new()
        }
    }

    pub async fn from_saved(saved: SavedGUIGroup) -> Self {
        Self {
            modal: None,
            name: saved.name,
            group: saved.group,
            block_config: BlockConfig::from_saved(saved.block_config)
        }
    }
    pub fn to_saved(&self) -> SavedGUIGroup {
        SavedGUIGroup {
            name: self.name.clone(),
            group: self.group.clone(),
            block_config: self.block_config.to_saved()
        }
    }
}

impl GUIGroup {
    // all_guigroups are two slices that contains every GUIGroup, except self
    // This is to avoid having a mutable and immutable reference to self.
    #[must_use]
    pub fn update(
        &mut self, 
        msg: Message, 
        all_guigroups: [&[GUIGroup]; 2], 
        request_job_tx: &mpsc::Sender<RequestJob>
    ) -> Action 
    {
        match msg {
            Message::Delete => {
                if let Group::Blocked(_) = self.group {
                    return Action::none();
                }

                Action::none_with_custom(CustomAction::Delete)
            }
            Message::EditGUIGroup => {
                let Group::Unblocked(targetable) = &self.group else {
                    return Action::none()
                };

                let group_editor = GroupEditor::with(self.name.clone(), targetable.clone());
                self.modal = Some(Modal::EditGUIGroup(group_editor));

                Action::none().open_modal()                
            }
            Message::GroupEditor(msg) => {
                let Some(Modal::EditGUIGroup(edit_guigroup)) = &mut self.modal else {
                    unreachable!()
                };

                let all_names = all_guigroups
                    .into_iter()
                    .flatten()
                    .map(|g| &g.name);

                let action = edit_guigroup.update(msg, all_names);

                self.handle_g_e_action(action)               
            }
            Message::BlockConfig(msg) => {
                let action = self.block_config.update(msg);

                self.handle_b_c_action(action)
            }
            Message::OpenBlockConfig => {
                self.modal = Some(Modal::BlockConfig);

                Action::none().open_modal()
            }
            Message::PendingBlockSaved => {
                let Group::PendingBlock(daemon_group) = self.group.clone() else {
                    unreachable!()
                };

                let block_task = send_request_job_task(
                    request_job_tx.clone(), 
                    Request::BlockGroup(daemon_group), 
                    |response| {
                        match response {
                            Response::BlockGroup(_group_id) => Message::Blocked,
                            other => panic!("Wrong response: {other:?}")
                        }
                    }
                );

                Action::none()
                    .add_task(block_task)
            }
            Message::Blocked => {
                let group = mem::replace(&mut self.group, Group::None);
                self.group = match group {
                    Group::PendingBlock(daemon_group) => Group::Blocked(daemon_group),
                    other => unreachable!("{other:?}")
                };

                self.modal = None;

                Action::none()
                    .close_modal()
                    .save()
            }
            Message::UnblockClicked => {
                let group_id = match &self.group {
                    Group::Blocked(daemon_group) => daemon_group.id(),
                    other => unreachable!("{other:?}")
                };

                let unblock_task = send_request_job_task(
                    request_job_tx.clone(), 
                    Request::UnblockGroup(group_id), 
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
                    Ok(daemon_group) => {
                        let targetable = daemon_group.into_config().targetable;
                        self.group = Group::Unblocked(targetable);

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
    fn handle_b_c_action(
        &mut self, action: b_c::Action
    ) -> Action 
    {
        let mut action = action.map_task(Message::BlockConfig);

        match action.custom_opt.take() {
            None => action.with_custom(None),
            Some(b_c::CA::Close) => {
                self.modal = None;

                action.with_custom(None).close_modal()
            }
            Some(b_c::CA::Block(block_rule_kind)) => {
                // We don't set `self.modal` to `None` yet,
                // but when we get `Message::Blocked(..)` so the modal
                // only closes when the block request is complete

                let targetable = {
                    let targetable_variant = mem::replace(&mut self.group, Group::None);

                    unwrap_variant!(targetable_variant, Group::Unblocked => a)
                };

                let group_config = GroupConfig {
                    targetable,
                    block_rule_kind
                };

                let daemon_group = DaemonGroup::from(group_config);

                self.group = Group::PendingBlock(daemon_group);
                let task_after_saving = Task::done(Message::PendingBlockSaved);

                action
                    .with_custom(None)
                    .save()
                    .add_task_after_saving(task_after_saving)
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
                let modal = self.modal
                    .take()
                    .expect("self.modal must be Some(Modal::EditSelf(ManageGroup)) \
                    if this function is called since the action is from ManageGroup::update(&mut self)");

                let group_editor = unwrap_variant!(modal, Modal::EditGUIGroup => yo);

                let (group_name, selected_exes, selected_websites) = group_editor.into_parts();

                let selected_exes: Vec<_> = selected_exes
                    .into_iter()
                    .map(|exe| PathBuf::from(exe.as_ref()))
                    .collect();

                let targetable = Targetable {
                    exes: selected_exes,
                    websites: selected_websites
                };

                self.name = group_name;
                self.group = Group::Unblocked(targetable);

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
        let (reply_tx, reply_rx) = oneshot::channel();

        request_job_tx.send((request, reply_tx)).await.unwrap();

        let response = reply_rx.await.unwrap();

        msg_from_response_f(response)
    })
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
                .view()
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
        let (text_str, message) = match self.group {
            Group::Blocked(_) => ("Unblock", Message::UnblockClicked),
            // The button won't be displayed when `self.group` is `Group::None`
            // since it is only set to that when the block config modal is on
            _ => ("Block", Message::OpenBlockConfig)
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

}


#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct SavedGUIGroup {
    name: String,
    group: Group,
    block_config: SavedBlockConfig
}

