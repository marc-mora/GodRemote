//! Los ficheros abiertos con «📝 Editar»: qué se sube y cuándo, con la conexión
//! en pie y con ella caída, y qué se pregunta si el del servidor ha cambiado.

use std::time::{Duration, Instant};

use super::*;
use crate::sftp::edit::{Failure, Saved, Stamp};

/// Cómo está el del servidor al bajarlo.
const THERE: Stamp = Stamp {
    size: 4,
    mtime: Some(1_700_000_000),
};
/// Y después de que alguien lo cambie.
const CHANGED: Stamp = Stamp {
    size: 9000,
    mtime: Some(1_700_009_000),
};

struct Editing {
    h: Harness,
    dir: tempfile::TempDir,
    copy: PathBuf,
}

/// Lo que se pide para subir.
#[derive(Debug, PartialEq)]
struct Save {
    id: u64,
    expected: Option<Stamp>,
    half: bool,
}

impl Editing {
    /// `script-remoto.sh`, abierto y con su copia bajada.
    fn new() -> Self {
        Self::from(Harness::new())
    }

    fn from(mut h: Harness) -> Self {
        h.sent();
        // (Que no se abra ningún editor de verdad.)
        h.view.editor = "/no/hay/ningun/editor/aqui".into();
        h.right_click("script-remoto.sh");
        h.click("📝 Editar");
        let sent = h.sent();
        let [SftpCmd::EditFetch { id, remote, .. }] = &sent[..] else {
            panic!("se esperaba la descarga");
        };
        assert_eq!(remote, "/srv/datos/script-remoto.sh");
        let dir = tempfile::tempdir().unwrap();
        let copy = dir.path().join("trabajo").join("script-remoto.sh");
        std::fs::create_dir(copy.parent().unwrap()).unwrap();
        std::fs::write(&copy, "uno\n").unwrap();
        h.view.edited[0].local = copy.clone();
        h.event(SftpEvent::EditFetched {
            id: *id,
            result: Ok(THERE),
        });
        h.settle();
        assert!(h.sees("En edición"));
        Self { h, dir, copy }
    }

    /// Se guarda la copia (con otro tamaño cada vez, para que se note).
    fn write(&self, text: &str) {
        std::fs::write(&self.copy, text).unwrap();
    }

    /// Pasa el tiempo de volver a mirar si se ha guardado algo. Devuelve lo
    /// que se manda subir.
    fn look(&mut self) -> Vec<Save> {
        let past = Instant::now().checked_sub(Duration::from_secs(2));
        self.h.view.last_edit_check = past.unwrap();
        self.h.settle();
        let sent = self.h.sent();
        sent.into_iter()
            .map(|cmd| match cmd {
                SftpCmd::EditSave {
                    id,
                    local,
                    remote,
                    expected,
                    half,
                } => {
                    assert_eq!(local, self.copy);
                    assert_eq!(remote, "/srv/datos/script-remoto.sh");
                    Save { id, expected, half }
                }
                _ => panic!("se esperaba una subida"),
            })
            .collect()
    }

    /// Se guarda, y se pide subirlo.
    fn save(&mut self, text: &str) -> u64 {
        self.write(text);
        let [Save { id, .. }] = self.look()[..] else {
            panic!("se esperaba una subida");
        };
        id
    }

    fn saved(&mut self, id: u64, result: Result<Saved, Failure>) {
        self.h.event(SftpEvent::EditSaved { id, result });
        self.h.settle();
    }

    /// Se enciende el modo sudo (y se vuelve a leer la carpeta).
    fn sudo(&mut self) {
        self.h.dont_look();
        self.h.event(SftpEvent::Sudo {
            on: true,
            error: None,
        });
        self.h.settle();
        self.h.sent();
    }

    /// Lo que se perdería de vista al cerrar.
    fn unsent(&self) -> Vec<Unsent> {
        self.h.view.unsent_edits(true)
    }
}

fn failure(text: &str, connection: bool) -> Failure {
    Failure {
        text: text.into(),
        connection,
    }
}

/// Lo guardado durante el corte se sube al volver, comprobando antes que el
/// del servidor sigue como se dejó.
#[test]
fn what_is_saved_during_the_outage_is_uploaded_afterwards() {
    let mut e = Editing::new();
    assert_eq!(e.look(), [], "sin tocarlo no se sube nada");
    e.h.lose();
    assert!(e.unsent().is_empty() && e.h.view.is_watching());
    e.write("uno y dos\n");
    assert_eq!(e.look(), []);
    assert!(e.h.sees("Guardado en este equipo: se subirá al volver a conectar"));
    let waiting = Unsent {
        name: "script-remoto.sh".into(),
        copy: e.copy.clone(),
    };
    assert_eq!(e.unsent(), [waiting]);

    e.h.come_back();
    let sent = e.look();
    let [Save { id, .. }] = sent[..] else {
        panic!("{sent:?}");
    };
    assert_eq!(sent[0].expected, Some(THERE));
    assert!(!sent[0].half);
    assert_eq!(e.look(), [], "ya se está subiendo");
    let there = Stamp { size: 10, ..THERE };
    e.saved(id, Ok(Saved::Done(there)));
    assert!(e.h.sees("Subido a las") && e.unsent().is_empty());
    // Se vuelve a leer la carpeta, y la siguiente vez se compara con esto.
    assert!(matches!(e.h.sent()[..], [SftpCmd::List(_)]));
    e.write("uno, dos y tres\n");
    assert_eq!(e.look()[0].expected, Some(there));
}

/// Una subida que se corta puede dejar un trozo en el servidor: al repetirla se
/// avisa, para no tomarlo por un cambio de otro.
#[test]
fn an_upload_that_was_cut_is_repeated_knowing_it() {
    let mut e = Editing::new();
    let first = e.save("uno y dos\n");
    e.h.lose();
    assert_eq!(e.look(), []);
    e.h.come_back();
    let sent = e.look();
    assert_eq!(
        sent,
        [Save {
            id: sent[0].id,
            expected: Some(THERE),
            half: true
        }]
    );
    assert_ne!(sent[0].id, first);
    // El final de la primera, si llega tarde, ya no dice nada.
    e.saved(first, Ok(Saved::Done(CHANGED)));
    assert!(e.h.sees("Subiendo los cambios…") && !e.unsent().is_empty());
}

/// Lo que ha cambiado en el servidor no se pisa sin preguntar.
#[test]
fn a_file_changed_on_both_sides_is_asked_about() {
    let mut e = Editing::new();
    let id = e.save("uno y dos\n");
    e.saved(id, Ok(Saved::Changed(Some(CHANGED))));
    assert!(e.h.view.take_activity(), "hay algo que mirar");
    for text in [
        "«script-remoto.sh» ha cambiado en el servidor",
        "Tu copia",
        "10 B",
        "En el servidor",
        "8.8 KB",
        "Como estaba antes",
        "4 B",
    ] {
        assert!(e.h.sees(text), "{text}: {:?}", e.h.all_texts());
    }
    // Si se guarda otra vez con la pregunta delante, se enseña al volver a
    // mirar, no en el siguiente fotograma: sería leer el disco en cada uno.
    e.h.dont_look();
    e.write("uno, dos y 3\n");
    e.h.settle();
    assert!(e.h.sees("10 B") && !e.h.sees("13 B"));
    assert_eq!(e.look(), []);
    assert!(e.h.sees("13 B"));
    // Decidirlo luego no toca nada, aunque se guarde otra vez.
    e.h.click("Decidir luego");
    assert!(!e.h.sees("Tu copia"));
    e.write("uno, dos y tres\n");
    assert_eq!(e.look(), []);
    assert_eq!(e.unsent().len(), 1);
    // Comparar enseña los dos, y se sigue pudiendo decidir.
    e.h.click("Decidir…");
    assert!(e.h.all_texts().contains(&"Comparar"));
    e.h.click("Comparar");
    let compared = e.h.view.requests.compare.take();
    let theirs = FileRef::Tab("/srv/datos/script-remoto.sh".into());
    assert_eq!(compared, Some((FileRef::Local(e.copy.clone()), theirs)));

    // La mía: se sube si sigue estando lo que se ha enseñado.
    e.h.click("Decidir…");
    e.h.click("Subir la mía");
    let sent = e.h.sent();
    let [SftpCmd::EditSave { id, expected, .. }] = &sent[..] else {
        panic!("se esperaba una subida");
    };
    assert_eq!(*expected, Some(CHANGED));
    // Ha vuelto a cambiar entre tanto: se vuelve a preguntar.
    let again = Stamp {
        size: 77,
        ..CHANGED
    };
    e.saved(*id, Ok(Saved::Changed(Some(again))));
    assert!(e.h.sees("77 B") && e.h.sees("8.8 KB"));

    // La del servidor: se baja otra vez y no queda nada por subir.
    e.h.click("Traer la del servidor");
    let sent = e.h.sent();
    let [SftpCmd::EditFetch { id, local, .. }] = &sent[..] else {
        panic!("se esperaba la descarga");
    };
    assert_eq!(*local, e.copy);
    e.write("lo del servidor\n");
    e.h.event(SftpEvent::EditFetched {
        id: *id,
        result: Ok(again),
    });
    e.h.settle();
    assert!(e.h.sees("Traído del servidor a las"));
    assert_eq!(e.look(), []);
    assert!(e.unsent().is_empty());
}

/// Si desde «Comparar» los dos se quedan iguales, no queda nada que decidir;
/// si no, sigue pendiente, sin volver a preguntar.
#[test]
fn copying_while_comparing_can_settle_it() {
    let mut e = Editing::new();
    let id = e.save("uno y dos\n");
    e.saved(id, Ok(Saved::Changed(Some(CHANGED))));
    // Con la pregunta delante no se toca nada.
    e.h.view.copied_while_comparing();
    assert_eq!(e.look(), []);
    e.h.click("Comparar");
    e.h.view.take_activity();
    assert_eq!(e.look(), [], "aún no se ha copiado nada");

    // Se trae un trozo: todavía no son iguales.
    e.write("uno y nueve\n");
    e.h.view.copied_while_comparing();
    let [Save { id, expected, .. }] = e.look()[..] else {
        panic!("se esperaba mirar si ya son iguales");
    };
    assert_eq!(expected, Some(THERE), "lo de otro no se pisa");
    e.saved(id, Ok(Saved::Changed(Some(CHANGED))));
    assert!(e.h.sees("Sin subir: ha cambiado también en el servidor"));
    assert!(!e.h.sees("Tu copia") && !e.h.view.take_activity());
    assert_eq!(e.look(), [], "se mira una vez por copia");

    // Con la conexión caída se deja para la vuelta.
    e.h.lose();
    e.h.view.copied_while_comparing();
    assert_eq!(e.look(), []);
    e.h.come_back();
    let [Save { id, .. }] = e.look()[..] else {
        panic!("se esperaba mirarlo al volver");
    };
    e.saved(id, Ok(Saved::Done(CHANGED)));
    assert!(e.h.sees("Subido a las") && !e.h.sees("Decidir…"));
    assert!(e.unsent().is_empty());
    // Se vuelve a leer la carpeta, y lo siguiente que se guarde se sube como
    // siempre.
    assert!(matches!(e.h.sent()[..], [SftpCmd::List(_)]));
    e.save("uno, dos y tres\n");
}

/// Si lo han borrado, solo se puede volver a subir (o dejarlo).
#[test]
fn a_file_that_is_gone_can_only_be_uploaded_again() {
    let mut e = Editing::new();
    let id = e.save("uno y dos\n");
    e.saved(id, Ok(Saved::Changed(None)));
    assert!(e.h.sees("«script-remoto.sh» ya no está en el servidor"));
    assert!(e.h.sees("no está") && !e.h.sees("Traer la del servidor"));
    // (El «Comparar…» de la barra es otro.)
    assert!(!e.h.all_texts().contains(&"Comparar"));
    // Con la conexión caída no se pregunta: no se podría hacer.
    e.h.lose();
    assert!(!e.h.sees("Subir la mía"));
    e.h.come_back();
    e.h.click("Subir la mía");
    let sent = e.h.sent();
    assert!(matches!(
        sent[..],
        [SftpCmd::EditSave { expected: None, .. }]
    ));
}

/// Lo que el servidor no quiere no se repite solo; lo que corta la red, sí,
/// pero no sin parar.
#[test]
fn a_refused_upload_is_not_insisted_on() {
    let mut e = Editing::new();
    let id = e.save("uno y dos\n");
    e.saved(id, Err(failure("Permission denied", false)));
    assert!(e.h.sees("No se pudo subir: Permission denied"));
    assert_eq!(e.look(), []);
    assert_eq!(e.unsent().len(), 1);
    // Con sudo, o al guardar otra vez, se vuelve a intentar.
    e.sudo();
    let sent = e.look();
    assert!(sent.len() == 1 && sent[0].half);

    e.saved(sent[0].id, Err(failure("Timeout", true)));
    assert_eq!(e.look(), [], "se espera un poco");
}

/// Lo abierto con sudo no se puede subir sin él, y al volver no está.
#[test]
fn a_file_opened_with_sudo_waits_for_it() {
    let mut e = Editing::new();
    e.sudo();
    e.h.view.edited.clear();
    let mut e = Editing::from(e.h);
    e.h.lose();
    e.write("uno y dos\n");
    e.h.come_back();
    assert_eq!(e.look(), []);
    assert!(e.h.sees("para subirlo, enciende otra vez el modo sudo"));
    e.sudo();
    assert_eq!(e.look().len(), 1);
}

/// Una bajada que se corta se repite al volver; si el servidor dice que no,
/// se queda dicho.
#[test]
fn a_download_that_was_cut_is_repeated() {
    let mut h = Harness::new();
    h.view.edit_remote("script-remoto.sh");
    assert!(matches!(h.sent()[..], [SftpCmd::EditFetch { .. }]));
    h.lose();
    assert!(h.sees("Se descargará al volver a conectar"));
    // Sin conexión no se abre nada más.
    h.view.edit_remote("otro.txt");
    assert_eq!(h.view.edited.len(), 1);
    h.settle();
    assert!(h.sees("No hay conexión con el servidor"));
    h.reconnect_for_edit();
    let sent = h.sent();
    let [SftpCmd::EditFetch { id, .. }] = &sent[..] else {
        panic!("se esperaba la descarga");
    };
    h.event(SftpEvent::EditFetched {
        id: *id,
        result: Err(failure("Permission denied", false)),
    });
    h.settle();
    assert!(h.sees("No se pudo descargar: Permission denied"));
    h.reconnect_for_edit();
    assert!(h.sent().is_empty());
}

impl Harness {
    /// Se cae, vuelve, y ha pasado el tiempo de mirar lo que se edita.
    fn reconnect_for_edit(&mut self) {
        self.lose();
        self.come_back();
        let past = Instant::now().checked_sub(Duration::from_secs(2));
        self.view.last_edit_check = past.unwrap();
        self.settle();
    }
}

/// La copia de este equipo no se borra mientras tenga algo que el servidor no
/// ha recibido: ni al dejar de vigilarla ni al cerrar la pestaña.
#[test]
fn a_copy_with_changes_not_uploaded_is_never_deleted() {
    // Sin cambios, se va con la pestaña (y su carpeta).
    let e = Editing::new();
    let Editing { h, dir, copy } = e;
    drop(h);
    assert!(!copy.exists() && !dir.path().join("trabajo").exists());

    let e = Editing::new();
    e.write("uno y dos\n");
    let Editing { h, copy, .. } = &e;
    // (Para pintarlo vale lo que se vio la última vez; para cerrar, no.)
    assert!(h.view.unsent_edits(false).is_empty());
    assert_eq!(h.view.unsent_edits(true).len(), 1);
    assert_eq!(h.view.unsent_edits(false).len(), 1);
    let copy = copy.clone();
    let Editing { h, dir, .. } = e;
    drop(h);
    assert_eq!(std::fs::read_to_string(&copy).unwrap(), "uno y dos\n");
    drop(dir);

    // Al dejar de vigilarla se dice dónde queda.
    let mut e = Editing::new();
    e.h.lose();
    e.write("uno y dos\n");
    e.h.click("×");
    assert!(e.h.view.edited.is_empty() && e.copy.exists());
    let told = format!("la copia se queda en {}", e.copy.display());
    assert!(e.h.sees(&told), "{:?}", e.h.all_texts());
}
