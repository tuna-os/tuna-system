//! The D-Bus face of the helper: `org.tunaos.System1`.

use std::sync::Arc;

use async_trait::async_trait;
use zbus::message::Header;
use zbus::object_server::SignalEmitter;

use crate::engine::{Engine, Error, InFlight, Notifier, Operation};

/// What a call can fail with. The names are in `tuna_system_core::dbus::error`.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.tunaos.System1.Error")]
pub enum DbusError {
    #[zbus(error)]
    ZBus(zbus::Error),
    NotAllowed(String),
    Cancelled(String),
    Busy(String),
    NotImage(String),
    Failed(String),
    StateUnknown(String),
}

impl From<Error> for DbusError {
    fn from(e: Error) -> Self {
        match e {
            Error::NotAllowed(m) => DbusError::NotAllowed(m),
            Error::Cancelled => DbusError::Cancelled(e.to_string()),
            Error::Busy => DbusError::Busy(e.to_string()),
            Error::NotImage => DbusError::NotImage(e.to_string()),
            Error::Failed(m) => DbusError::Failed(m),
            Error::StateUnknown(m) => DbusError::StateUnknown(m),
        }
    }
}

pub struct System1 {
    engine: Arc<Engine>,
    wake: Box<dyn Fn() + Send + Sync>,
}

impl System1 {
    pub fn new(engine: Arc<Engine>, activity: Arc<tokio::sync::Notify>) -> Self {
        Self::with_wake(engine, move || activity.notify_one())
    }

    /// `wake` is what tells the idle waiter that a call came or went.
    pub fn with_wake(engine: Arc<Engine>, wake: impl Fn() + Send + Sync + 'static) -> Self {
        System1 {
            engine,
            wake: Box::new(wake),
        }
    }

    /// Counts the incoming call as active, then wakes the idle waiter, in
    /// this order: a waiter woken first could see the helper idle and quit.
    pub fn register_call(&self) -> InFlight<'_> {
        let call = self.engine.begin_call();
        (self.wake)();
        call
    }

    async fn call(
        &self,
        header: &Header<'_>,
        emitter: &SignalEmitter<'_>,
        op: Operation,
    ) -> Result<String, DbusError> {
        let call = self.register_call();
        let sender = header
            .sender()
            .ok_or_else(|| DbusError::NotAllowed("the caller has no bus name".into()))?
            .to_string();
        let tell = Tell(emitter.to_owned());
        let result = self.engine.run_registered(call, &sender, op, &tell).await;
        (self.wake)();
        Ok(result?)
    }
}

struct Tell(SignalEmitter<'static>);

#[async_trait]
impl Notifier for Tell {
    async fn changed(&self, current: Option<Operation>) {
        let name = current.map(Operation::name).unwrap_or("");
        let _ = System1::operation_changed(&self.0, name).await;
    }
}

#[zbus::interface(name = "org.tunaos.System1")]
impl System1 {
    /// The state of the system as the text of `bootc status`.
    async fn get_status(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<String, DbusError> {
        self.call(&header, &emitter, Operation::Read).await
    }

    /// Asks the image source for a newer version, then returns the state.
    async fn check_for_update(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<String, DbusError> {
        self.call(&header, &emitter, Operation::Check).await
    }

    /// Downloads the newer version, then returns the state.
    async fn install_update(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<String, DbusError> {
        self.call(&header, &emitter, Operation::Install).await
    }

    /// Queues the previous version for the next restart, then returns the state.
    async fn go_back(
        &self,
        #[zbus(header)] header: Header<'_>,
        #[zbus(signal_emitter)] emitter: SignalEmitter<'_>,
    ) -> Result<String, DbusError> {
        self.call(&header, &emitter, Operation::GoBack).await
    }

    /// The operation that runs now (`check`, `install`, `go-back`), or empty.
    #[zbus(property(emits_changed_signal = "false"))]
    async fn operation(&self) -> String {
        self.engine
            .current()
            .map(Operation::name)
            .unwrap_or("")
            .to_string()
    }

    /// Sent when `Operation` changes.
    #[zbus(signal)]
    async fn operation_changed(emitter: &SignalEmitter<'_>, name: &str) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use zbus::DBusError as _;

    use super::*;
    use tuna_system_core::dbus::error;

    // The app matches these names as strings, so they must be what goes on the bus.
    #[test]
    fn every_engine_error_has_the_name_the_app_reads() {
        let cases = [
            (Error::NotAllowed("why".into()), error::NOT_ALLOWED),
            (Error::Cancelled, error::CANCELLED),
            (Error::Busy, error::BUSY),
            (Error::NotImage, error::NOT_IMAGE),
            (Error::Failed("why".into()), error::FAILED),
            (Error::StateUnknown("why".into()), error::STATE_UNKNOWN),
        ];
        for (engine_error, name) in cases {
            assert_eq!(DbusError::from(engine_error).name().as_str(), name);
        }
    }

    #[test]
    fn cancelled_and_busy_keep_their_message() {
        for engine_error in [Error::Cancelled, Error::Busy] {
            let message = engine_error.to_string();
            let sent = DbusError::from(engine_error);
            assert_eq!(sent.description(), Some(message.as_str()));
        }
    }
}
