use std::net::TcpListener;

struct PanicBridge;

impl PanicBridge {
    fn install() {
        let _ = std::panic::take_hook();
    }
}

fn free_panic_hook() {
    std::panic::set_hook(Box::new(|_| {}));
}

fn free_tcp_bind() {
    let _ = TcpListener::bind("127.0.0.1:0");
}

fn main() {
    let _ = std::panic::take_hook();
    let _ = TcpListener::bind("127.0.0.1:0");
    PanicBridge::install();
    free_panic_hook();
    free_tcp_bind();
}
