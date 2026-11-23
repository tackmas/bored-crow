
use std::error::{Error as ErrorT};
use std::fmt::{Debug, Display};

use std::panic::Location;

use anyhow::{Context};

pub type Result<T> = std::result::Result<T, Error>;

#[must_use]
#[derive(Debug)]
pub struct Error(anyhow::Error);

impl Error {
    pub fn into_anyhow(self) -> anyhow::Error {
        self.0
    }

    pub fn from_boxed<C>(boxed: Box<dyn ErrorT + Send + Sync + 'static>, ctx: C) -> Self 
    where 
        C: Display + Send + Sync + 'static
    {
        Self(anyhow::Error::from_boxed(boxed)
            .context(ctx))
    }

}

impl<C> From<C> for Error 
where 
    C: Display + Debug + Send + Sync + 'static
{
    fn from(value: C) -> Self {
        Self(anyhow::Error::msg(value))
    }
}

pub trait ContextExt<T> {
    #[must_use]
    #[track_caller]
    fn with_ctx<C>(self, msg: impl FnOnce() -> C) -> Result<T>
    where
        C: Display + Send + Sync + 'static;
}

impl<T, E> ContextExt<T> for std::result::Result<T, E>
where
    E: ErrorT + Send + Sync + 'static
{
    #[track_caller]
    fn with_ctx<C>(self, ctx: impl FnOnce() -> C) -> Result<T>
    where
        C: Display + Send + Sync + 'static
    {
        let location = Location::caller(); 
        self.with_context(move || format!("{} (at {location})", ctx()))
            .map_err(Error)
    }
}
