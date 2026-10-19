use iced::Task;

#[derive(Clone, Copy, Debug)]
pub enum ModalAction {
    None,
    Close,
    Open,
}

pub struct Action<C, M> {
    pub custom_opt: Option<C>,
    pub task: Task<M>,
    pub modal: ModalAction,
    pub save: Save<M>,
}

#[derive(Debug)]
pub enum Save<M> {
    No,
    Yes { task_after_saving: Task<M> },
}

impl<C, M> Action<C, M> 
where 
    M: 'static
{
    pub fn none() -> Self {
        Self {
            custom_opt: None,
            task: Task::none(),
            modal: ModalAction::None,
            save: Save::No,
        }
    }
    pub fn with_custom<C2>(self, custom: Option<C2>) -> Action<C2, M> {
        Action {
            custom_opt: custom,
            task: self.task,
            modal: self.modal,
            save: self.save,
        }
    }
    pub fn none_with_custom(custom: C) -> Self {
        Self::none().with_custom(Some(custom))
    }
    pub fn map_custom<C2, F>(self, mapper: F) -> Action<C2, M>
    where
        F: FnOnce(Option<C>) -> Option<C2>,
    {
        Action {
            custom_opt: mapper(self.custom_opt),
            task: self.task,
            modal: self.modal,
            save: self.save,
        }
    }
    pub fn add_task(self, task: Task<M>) -> Self {
        Self {
            custom_opt: self.custom_opt,
            task: Task::batch([self.task, task]),
            modal: self.modal,
            save: self.save,
        }
    }
    // Panics if save is disabled
    pub fn add_task_after_saving(self, to_add: Task<M>) -> Self {
        let Save::Yes { task_after_saving } = self.save else {
            panic!("Save is disabled");
        };

        let task_after_saving = Task::batch([task_after_saving, to_add]);
        let save = Save::Yes { task_after_saving };

        Self {
            custom_opt: self.custom_opt,
            task: self.task,
            modal: self.modal,
            save
        }
    }
    
    pub fn map_task<M2, F>(self, mapper: F) -> Action<C, M2>
    where
        M: Send + 'static,
        M2: Send + 'static,
        F: FnMut(M) -> M2 + Clone + Send + 'static,
    {

        Action {
            custom_opt: self.custom_opt,
            task: self.task.map(mapper.clone()),
            modal: self.modal,
            save: self.save.map(mapper),
        }
    }
    pub fn close_modal(self) -> Self {
        Self {
            custom_opt: self.custom_opt,
            task: self.task,
            modal: ModalAction::Close,
            save: self.save,
        }
    }
    pub fn open_modal(self) -> Self {
        Self {
            custom_opt: self.custom_opt,
            task: self.task,
            modal: ModalAction::Open,
            save: self.save,
        }
    }
    pub fn save(self) -> Self {
        Self {
            custom_opt: self.custom_opt,
            task: self.task,
            modal: self.modal,
            save: Save::Yes { task_after_saving: Task::none() },
        }
    }
}

impl<M> Save<M> {
    fn map<M2>(self, mapper: impl FnMut(M) -> M2 + Send + 'static) -> Save<M2>
    where
        M: Send + 'static,
        M2: Send + 'static,
    {
        match self {
            Save::No => Save::No,
            Save::Yes { task_after_saving } => Save::Yes { task_after_saving: task_after_saving.map(mapper)},
        }
    }
}

pub fn handle_modal_action<M>(
    modal: &mut Option<M>,
    modal_action: ModalAction,
    into_modal: impl FnOnce() -> M,
) {
    match modal_action {
        ModalAction::None => (),
        ModalAction::Close => *modal = None,
        ModalAction::Open => *modal = Some(into_modal()),
    }
}