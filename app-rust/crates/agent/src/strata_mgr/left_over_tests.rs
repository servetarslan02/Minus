use std::io::{Read, Write};

#[test]
fn a_silent_port_is_waited_for_and_an_answering_one_is_kept() {
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    let dying = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(700));
        drop(silent);
    });
    assert!(super::left_over_closes(port));
    dying.join().unwrap();

    let alive = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = alive.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut stream in alive.incoming().flatten() {
            let _ = stream.read(&mut [0u8; 256]);
            let _ = stream.write_all(b"HTTP/1.0 200 OK\r\n\r\n");
        }
    });
    assert!(!super::left_over_closes(port));
}
