
use std::sync::{OnceLock};

use strum::{IntoStaticStr};

use tokio::sync::{mpsc};
use tokio::{task};

use super::{run, Targets};

static KILLER: OnceLock<Killer> = OnceLock::new();

#[derive(Debug)]
pub struct Killer {
    sender: mpsc::Sender<Message> 
}

impl Killer {
    pub async fn init() {
        if KILLER.get().is_some() {
            panic!("KILLER is already initalized")
        }

        let (sender, reciever) = mpsc::channel(10);

        task::spawn(
            run::run_killer(KillReciever(reciever))
        );

        let _res = KILLER.set(Killer { sender });
    }
    pub async fn get() -> &'static Self {
        match KILLER.get() {
            Some(killer) => killer,
            None => {
                Killer::init().await;

                KILLER.get().expect("Killer::init() initializes the OnceLock")
            }
        }
    }
    pub async fn init2() -> KillReciever {
        if KILLER.get().is_some() {
            panic!("KILLER is already initalized")
        }

        let (sender, reciever) = mpsc::channel(10);

        KILLER.set(Killer { sender }).unwrap();     

        KillReciever(reciever)   
    } 
    pub async fn send(msg: Message) {
        let killer = Killer::get().await;

        killer.sender.send(msg)
            .await
            .expect(
                "Reciever should never be dropped, since it lives forever \
                in a loop in `run_killer()` after `self` has been initialized"
            );       
    }
    pub async fn target(
        targetable: Targets, browsers_without_extension: bool
    ) {
        Killer::send(Message::Target { targetable, browsers_without_extension }).await;
    }
    pub async fn untarget(
        targetable: Targets, browsers_without_extension: bool
    ) {
        Killer::send(Message::Untarget { targetable, browsers_without_extension }).await;
    }
}

#[derive(Debug, IntoStaticStr)]
pub enum Message {
    Target { targetable: Targets, browsers_without_extension: bool },
    Untarget { targetable: Targets, browsers_without_extension: bool },
}

pub struct KillReciever(mpsc::Receiver<Message>);

impl KillReciever {
    pub async fn recv(&mut self) -> Message {
        self.0
            .recv()
            .await
            .expect("Sender half is 'static, and can therefore never be dropped")
    } 
}