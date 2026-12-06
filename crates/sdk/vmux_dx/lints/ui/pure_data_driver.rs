use std::sync::mpsc;

struct StatefulDriver {
    count: usize,
    rx: mpsc::Receiver<()>,
}

impl StatefulDriver {
    fn bump(&mut self) {
        self.count += 1;
        let _ = self.rx.try_recv();
    }
}

fn spawn_unmanaged() -> StatefulDriver {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(());
    });
    StatefulDriver { count: 0, rx }
}

struct StatelessIo;

impl StatelessIo {
    fn read_length(bytes: &[u8]) -> usize {
        bytes.len()
    }
}

fn main() {
    let mut driver = spawn_unmanaged();
    driver.bump();
    let _ = StatelessIo::read_length(b"ok");
}
