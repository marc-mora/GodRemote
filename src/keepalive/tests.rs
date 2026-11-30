use std::time::Duration;

use super::*;

#[test]
fn defaults_keep_the_old_behaviour() {
    let k = Keepalive::default();
    assert_eq!((k.interval, k.max), (30, 4));
    let config = k.ssh_config();
    assert_eq!(config.keepalive_interval, Some(Duration::from_secs(30)));
    assert_eq!(config.keepalive_max, 4);
    // Cuatro sin respuesta y el plazo del último: dos minutos y medio.
    assert_eq!(k.gives_up_after(), Some(Duration::from_secs(150)));
}

#[test]
fn ssh_config_never_sets_an_inactivity_timeout() {
    // Con él, russh cerraría las sesiones que pasan un rato sin tráfico de
    // la aplicación aunque el servidor conteste a los keepalives.
    for k in [
        Keepalive::default(),
        Keepalive::OFF,
        Keepalive {
            interval: 5,
            max: 0,
        },
        Keepalive {
            interval: 1,
            max: 1,
        },
    ] {
        assert_eq!(k.ssh_config().inactivity_timeout, None, "{k:?}");
    }
}

#[test]
fn zero_disables_sending_or_giving_up() {
    let off = Keepalive::OFF.ssh_config();
    assert_eq!(off.keepalive_interval, None);
    assert_eq!(Keepalive::OFF.gives_up_after(), None);
    assert!(!Keepalive::OFF.is_enabled());
    // Se manda, pero nunca se da por perdida (russh: máximo 0 = nunca).
    let forever = Keepalive {
        interval: 20,
        max: 0,
    };
    assert_eq!(
        forever.ssh_config().keepalive_interval,
        Some(Duration::from_secs(20))
    );
    assert_eq!(forever.ssh_config().keepalive_max, 0);
    assert_eq!(forever.gives_up_after(), None);
}

#[test]
fn out_of_range_values_are_clamped() {
    let wild = Keepalive {
        interval: u32::MAX,
        max: u32::MAX,
    }
    .sanitized();
    assert_eq!(wild.interval, MAX_INTERVAL);
    assert_eq!(wild.max, MAX_UNANSWERED);
    assert_eq!(
        Keepalive {
            interval: u32::MAX,
            max: 2
        }
        .period(),
        Some(Duration::from_secs(u64::from(MAX_INTERVAL)))
    );
}

#[test]
fn json_names_and_old_files() {
    let k = Keepalive {
        interval: 15,
        max: 3,
    };
    let text = serde_json::to_string(&k).unwrap();
    assert_eq!(text, r#"{"cada":15,"sin_respuesta":3}"#);
    assert_eq!(serde_json::from_str::<Keepalive>(&text).unwrap(), k);
    // Lo que falte toma el valor de siempre.
    let partial: Keepalive = serde_json::from_str(r#"{"cada":10}"#).unwrap();
    assert_eq!((partial.interval, partial.max), (10, 4));
    // Un equipo de antes no tiene keepalive propio.
    let old: Session = serde_json::from_str(r#"{"name":"viejo","host":"h"}"#).unwrap();
    assert_eq!(old.keepalive, None);
}

#[test]
fn the_host_value_wins_over_the_general_one() {
    let mut session = Session::default();
    // (El general puede haberlo cambiado otra prueba: se compara con él.)
    assert_eq!(for_session(&session), current());
    session.keepalive = Some(Keepalive {
        interval: 7,
        max: 2,
    });
    assert_eq!(
        for_session(&session),
        Keepalive {
            interval: 7,
            max: 2
        }
    );
    session.keepalive = Some(Keepalive {
        interval: 99_999,
        max: 2,
    });
    assert_eq!(for_session(&session).interval, MAX_INTERVAL);
}

#[test]
fn folders_pass_their_keepalive_to_hosts_without_one() {
    use crate::model::{Folder, FolderDefaults, Node, Tree};
    let mut tree = Tree::default();
    let folder = tree.add_folder(None, "lenta");
    if let Some(Node::Folder(Folder { defaults, .. })) = tree.find_mut(folder) {
        *defaults = FolderDefaults {
            keepalive: Some(Keepalive {
                interval: 10,
                max: 6,
            }),
            ..Default::default()
        };
    }
    let plain = Session::default();
    let own = Session {
        keepalive: Some(Keepalive::OFF),
        ..Default::default()
    };
    tree.insert(Some(folder), Node::Session(plain.clone()));
    tree.insert(Some(folder), Node::Session(own.clone()));
    let resolved = tree.resolved_session(plain.id).unwrap();
    assert_eq!(
        resolved.keepalive,
        Some(Keepalive {
            interval: 10,
            max: 6
        })
    );
    // El suyo, aunque sea «desactivado», manda sobre el de la carpeta.
    assert_eq!(
        tree.resolved_session(own.id).unwrap().keepalive,
        Some(Keepalive::OFF)
    );
    let inherited = tree.inherited(Some(folder));
    assert_eq!(
        inherited.keepalive.map(|(name, _)| name),
        Some("lenta".into())
    );
}

#[tokio::test]
async fn tcp_keepalive_is_set_on_the_socket() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let stream = tokio::net::TcpStream::connect(("127.0.0.1", port))
        .await
        .unwrap();
    let socket = socket2::SockRef::from(&stream);
    assert!(!socket.keepalive().unwrap());
    // Sin intervalo no se toca.
    Keepalive::OFF.apply_tcp(&stream).unwrap();
    assert!(!socket.keepalive().unwrap());
    Keepalive {
        interval: 12,
        max: 3,
    }
    .apply_tcp(&stream)
    .unwrap();
    assert!(socket.keepalive().unwrap());
    #[cfg(target_os = "linux")]
    {
        assert_eq!(
            socket.tcp_keepalive_time().unwrap(),
            Duration::from_secs(12)
        );
        assert_eq!(
            socket.tcp_keepalive_interval().unwrap(),
            Duration::from_secs(12)
        );
        assert_eq!(socket.tcp_keepalive_retries().unwrap(), 3);
    }
}
