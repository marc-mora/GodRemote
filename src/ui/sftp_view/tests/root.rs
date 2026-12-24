//! De qué paneles sale lo que se abre como root.

use super::*;
use crate::sftp::root::PaneLink;

/// Solo lo del panel que tiene el modo sudo encendido, y mientras lo tenga.
#[test]
fn only_a_panel_in_sudo_mode_lends_its_root_session() {
    let mut h = Harness::new();
    h.dont_look();
    // (Con un número suyo: de cada equipo se recuerda la última carpeta, y las
    // pruebas van a la vez.)
    let left = PaneHost {
        id: uuid::Uuid::from_u128(77),
        ..hosts()[1].clone()
    };
    let files = [
        FileRef::Tab("/etc/shadow".into()),
        FileRef::Host {
            id: left.id,
            path: "/etc/shadow".into(),
        },
        FileRef::Host {
            id: uuid::Uuid::from_u128(1),
            path: "/etc/shadow".into(),
        },
        FileRef::Local("/etc/shadow".into()),
    ];
    let as_root = |h: &Harness| {
        let link = |file| h.view.root_link(file).is_some();
        files.each_ref().map(link)
    };
    let mode = |on| SftpEvent::Sudo { on, error: None };
    let mut left = h.attach_left(left);
    assert_eq!(as_root(&h), [false; 4]);

    left.sent();
    left.events.send(mode(true)).unwrap();
    h.settle();
    assert_eq!(as_root(&h), [false, true, false, false]);
    // Y se le pide su sesión, para no tener que esperar al abrir algo.
    assert!(matches!(left.sent()[..], [SftpCmd::ShareFs(_), ..]));

    h.event(mode(true));
    left.events.send(mode(false)).unwrap();
    h.settle();
    assert_eq!(as_root(&h), [true, false, false, false]);

    // Un «no» de sudo no enciende nada.
    h.event(SftpEvent::Sudo {
        on: false,
        error: Some("La contraseña de sudo no vale".into()),
    });
    h.settle();
    assert_eq!(as_root(&h), [false; 4]);
    // Se dice por qué, hasta que se enciende.
    const FAILED: &str = "No se ha podido usar sudo: La contraseña de sudo no vale";
    assert!(h.sees(FAILED));
    h.event(mode(true));
    h.settle();
    assert!(!h.sees(FAILED));
}

/// Al volver de un corte con el modo apagado, lo que ya se había abierto como
/// root usará la conexión nueva.
#[test]
fn the_new_connection_is_offered_after_an_outage() {
    let mut h = Harness::new();
    h.dont_look();
    h.event(SftpEvent::Sudo {
        on: true,
        error: None,
    });
    h.settle();
    let link: Option<PaneLink> = h.view.root_link(&FileRef::Tab("/etc/shadow".into()));
    assert!(link.is_some());
    h.lose();
    let shares = |sent: Vec<SftpCmd>| {
        let shared = sent.iter().filter(|c| matches!(c, SftpCmd::ShareFs(_)));
        shared.count()
    };
    h.sent();
    h.reconnect(None);
    h.event(SftpEvent::Ready {
        home: "/home/ana".into(),
    });
    h.settle();
    assert_eq!(shares(h.sent()), 1);
    assert!(
        h.view
            .root_link(&FileRef::Tab("/etc/shadow".into()))
            .is_none()
    );
}
