use core::{error::Error, fmt, future::Ready};

use rmcp::{RoleServer, transport::Transport};

#[derive(Debug)]
pub struct Never(!);

impl fmt::Display for Never {
    fn fmt(&self, _: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
    }
}

impl Error for Never {}

#[allow(refining_impl_trait)]
impl Transport<RoleServer> for Never {
    type Error = Self;

    fn send(
        &mut self,
        _item: rmcp::service::TxJsonRpcMessage<RoleServer>,
    ) -> Ready<Result<(), Self::Error>> {
        self.0
    }

    fn receive(&mut self) -> Ready<Option<rmcp::service::RxJsonRpcMessage<RoleServer>>> {
        self.0
    }

    fn close(&mut self) -> Ready<Result<(), Self::Error>> {
        self.0
    }
}
