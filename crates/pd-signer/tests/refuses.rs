use std::process::Command;

#[test]
fn the_signer_refuses_to_run() {
    let output = Command::new(env!("CARGO_BIN_EXE_desk-signer"))
        .output()
        .expect("the signer binary runs");
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
}
