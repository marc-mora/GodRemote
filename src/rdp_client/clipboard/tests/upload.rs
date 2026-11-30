//! Subir ficheros (de este equipo al remoto) contra el extremo servidor de
//! IronRDP, imitando lo que hace Windows al pegar: bloquea lo ofrecido,
//! pide la lista, pregunta el tamaño de cada fichero y lo lee a trozos, con
//! un flujo (`streamId`) nuevo en cada petición. Y sus rarezas: pedir datos
//! antes de la lista, copiar otra cosa en medio, dejar una subida a medias
//! o no desbloquear nunca.

use std::collections::BTreeMap;
use std::path::PathBuf;

use ironrdp_cliprdr::pdu::{ClipboardPdu, LockDataId};

use super::*;

const MIB: usize = 1024 * 1024;

/// Contenido de prueba que no se repite en trozos cortos: un trozo
/// desplazado o repetido no pasaría por bueno.
fn content(size: usize, seed: u64) -> Vec<u8> {
    let mut state = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..size)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state >> 24) as u8
        })
        .collect()
}

/// Ficheros de una carpeta de pruebas: nombre → contenido.
struct Local {
    dir: tempfile::TempDir,
    files: BTreeMap<String, Vec<u8>>,
}

impl Local {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
            files: BTreeMap::new(),
        }
    }

    /// Crea `name` (en una subcarpeta `sub`, si se da) con `size` bytes.
    fn add(&mut self, sub: &str, name: &str, size: usize) -> PathBuf {
        let folder = self.dir.path().join(sub);
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        let data = content(size, self.files.len() as u64 + size as u64);
        std::fs::write(&path, &data).unwrap();
        self.files.insert(name.to_string(), data);
        path
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }
}

/// Cómo pega el remoto.
#[derive(Debug, Clone, Copy)]
struct Paste {
    /// Bytes que pide de cada vez.
    chunk: u32,
    /// Bloqueo propio que envía al empezar a pegar (como Windows) y con el
    /// que pide los datos; sin él, el que IronRDP pone solo al recibir la
    /// lista de formatos (si se negoció).
    lock: Option<u32>,
    /// Pide la lista de ficheros antes que los datos.
    list_first: bool,
    /// Desbloquea al terminar.
    unlock: bool,
    /// Deja de pedir tras estos bytes de cada fichero (pegado cancelado).
    stop_after: Option<u64>,
}

impl Default for Paste {
    fn default() -> Self {
        Self {
            chunk: 64 * 1024,
            lock: None,
            list_first: true,
            unlock: false,
            stop_after: None,
        }
    }
}

/// Lo que se ha pegado: ruta en el remoto (`carpeta\\nombre`) → contenido.
type Pasted = BTreeMap<String, Vec<u8>>;

impl Wire {
    fn server_lock(&mut self, id: u32, lock: bool) {
        let pdu = if lock {
            ClipboardPdu::LockData(LockDataId(id))
        } else {
            ClipboardPdu::UnlockData(LockDataId(id))
        };
        self.deliver_to_client(vec![SvcMessage::from(pdu)]);
    }

    /// Ofrece `paths` como lo haría la interfaz, con este texto en el
    /// portapapeles local, y comprueba que el remoto acepta la oferta.
    fn offer(&mut self, paths: Vec<PathBuf>, local_text: Option<&str>) {
        let copies = self.log.lock().unwrap().copies.len();
        self.order(FileOrder::Offer {
            paths,
            local_text: local_text.map(str::to_string),
        });
        let (text, error) = self.notices().last().cloned().expect("aviso de la oferta");
        assert!(!error, "{text}");
        assert_eq!(self.log.lock().unwrap().copies.len(), copies + 1);
    }

    /// El Ctrl+V con que se pega en el remoto: la interfaz entrega antes el
    /// texto del portapapeles local (si lo hay).
    fn ctrl_v(&mut self, local_text: Option<&str>) {
        if let Some(text) = local_text {
            assert!(
                !self.local_copy(text),
                "el texto de siempre no debe sustituir a los ficheros ofrecidos"
            );
        }
    }

    /// Pide al cliente una petición de contenido y devuelve la respuesta.
    fn ask_contents(&mut self, request: FileContentsRequest) -> Option<Vec<u8>> {
        let stream_id = request.stream_id;
        let messages = self.server.request_file_contents(request).unwrap();
        self.deliver_to_client(messages.into());
        let (answered, data) = self
            .log
            .lock()
            .unwrap()
            .file_responses
            .pop()
            .expect("respuesta a la petición");
        assert_eq!(answered, stream_id);
        data
    }

    /// El remoto pega lo que tiene en su portapapeles (lo último ofrecido):
    /// `count` entradas.
    fn paste(&mut self, count: usize, how: Paste) -> Pasted {
        static STREAM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(1);
        let next_stream = || STREAM.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        if let Some(id) = how.lock {
            self.server_lock(id, true);
        }
        // La lista (o, con prisa, solo ficheros: índice → nombre).
        let entries: Vec<(String, bool)> = if how.list_first {
            let format = self
                .log
                .lock()
                .unwrap()
                .copies
                .last()
                .and_then(|formats| {
                    formats
                        .iter()
                        .find(|f| f.name() == Some(&ClipboardFormatName::FILE_LIST))
                        .map(ClipboardFormat::id)
                })
                .expect("lista de formatos con ficheros");
            let request = self.server.initiate_paste(format).unwrap();
            self.deliver_to_client(request.into());
            let list = self.log.lock().unwrap().file_lists.last().cloned().unwrap();
            assert_eq!(list.len(), count, "{list:?}");
            list.iter()
                .map(|file| {
                    let name = match &file.relative_path {
                        Some(path) => format!("{path}\\{}", file.name),
                        None => file.name.clone(),
                    };
                    let dir = file
                        .attributes
                        .is_some_and(|a| a.contains(ClipboardFileAttributes::DIRECTORY));
                    (name, dir)
                })
                .collect()
        } else {
            (0..count).map(|i| (format!("#{i}"), false)).collect()
        };
        let mut pasted = Pasted::new();
        for (index, (name, dir)) in entries.into_iter().enumerate() {
            if dir {
                continue;
            }
            let index = i32::try_from(index).unwrap();
            // El tamaño, con un flujo…
            let size = self
                .ask_contents(FileContentsRequest {
                    stream_id: next_stream(),
                    index,
                    flags: FileContentsFlags::SIZE,
                    position: 0,
                    requested_size: 8,
                    data_id: how.lock,
                })
                .expect("tamaño");
            let size = u64::from_le_bytes(size.try_into().expect("8 bytes"));
            // …y los datos, a trozos, cada uno con otro.
            let mut data = Vec::new();
            while (data.len() as u64) < size {
                if how.stop_after.is_some_and(|stop| data.len() as u64 >= stop) {
                    break;
                }
                let left = size - data.len() as u64;
                let requested = u32::try_from(left.min(u64::from(how.chunk))).unwrap();
                let chunk = self
                    .ask_contents(FileContentsRequest {
                        stream_id: next_stream(),
                        index,
                        flags: FileContentsFlags::RANGE,
                        position: data.len() as u64,
                        requested_size: requested,
                        data_id: how.lock,
                    })
                    .unwrap_or_else(|| panic!("error al leer {name} desde {}", data.len()));
                // Nunca menos de lo pedido antes del final: Windows lo
                // tomaría por el final del fichero.
                assert_eq!(chunk.len(), requested as usize, "{name}");
                data.extend(chunk);
            }
            pasted.insert(name, data);
        }
        if how.unlock
            && let Some(id) = how.lock
        {
            self.server_lock(id, false);
        }
        pasted
    }
}

/// Lo pegado es justo lo de `local` (por nombre).
fn check(pasted: &Pasted, local: &Local, names: &[&str]) {
    let expected: Vec<(String, &[u8])> = names
        .iter()
        .map(|name| (name.to_string(), local.files[*name].as_slice()))
        .collect();
    check_as(pasted, &expected);
}

/// Lo pegado es justo esto (ruta en el remoto → contenido).
fn check_as(pasted: &Pasted, expected: &[(String, &[u8])]) {
    assert_eq!(pasted.len(), expected.len(), "{:?}", pasted.keys());
    for (name, want) in expected {
        let got = pasted.get(name).unwrap_or_else(|| panic!("falta {name}"));
        assert!(
            got == want,
            "{name}: {} bytes en vez de {}",
            got.len(),
            want.len()
        );
    }
}

#[test]
fn one_five_and_twenty_files_arrive_whole() {
    let mut local = Local::new();
    let mut wire = Wire::with_files();
    wire.start();
    let text = Some("lo que había copiado");

    // Uno de 1 MiB.
    let one = local.add("", "uno.bin", MIB);
    wire.offer(vec![one], text);
    wire.ctrl_v(text);
    let pasted = wire.paste(1, Paste::default());
    check(&pasted, &local, &["uno.bin"]);

    // Cinco, con nombres con eñes y espacios, uno vacío.
    let five = [
        ("vacío.txt", 0),
        ("informe ñ.txt", 13),
        ("con espacios y Ñandú.bin", MIB),
        ("a.txt", 100),
        ("b c.txt", 64 * 1024 + 3),
    ];
    let paths = five
        .iter()
        .map(|(name, size)| local.add("cinco", name, *size))
        .collect();
    wire.offer(paths, text);
    wire.ctrl_v(text);
    let pasted = wire.paste(5, Paste::default());
    check(&pasted, &local, &five.map(|(name, _)| name));

    // Veinte de tamaños variados, en una carpeta: la carpeta y su contenido.
    let names: Vec<String> = (0..20).map(|i| format!("fichero {i:02} ñ.dat")).collect();
    for (i, name) in names.iter().enumerate() {
        local.add("veinte", name, (i * 7919) % 300_000);
    }
    wire.offer(vec![local.path("veinte")], text);
    wire.ctrl_v(text);
    let pasted = wire.paste(21, Paste::default());
    let expected: Vec<(String, &[u8])> = names
        .iter()
        .map(|name| (format!("veinte\\{name}"), local.files[name].as_slice()))
        .collect();
    check_as(&pasted, &expected);
    assert!(wire.notices().iter().all(|(_, error)| !error));
}

#[test]
fn a_50_mib_file_is_served_whole_even_in_big_chunks() {
    let mut local = Local::new();
    let big = local.add("", "grande 50 MiB.iso", 50 * MIB);
    let mut wire = Wire::with_files();
    wire.start();
    wire.offer(vec![big], None);
    // Windows lee como quiere: trozos de más de 4 MiB (lo que antes se
    // servía como mucho) y trozos pequeños.
    for chunk in [8 * MIB as u32, MIB as u32] {
        let pasted = wire.paste(
            1,
            Paste {
                chunk,
                ..Paste::default()
            },
        );
        check(&pasted, &local, &["grande 50 MiB.iso"]);
    }
}

#[test]
fn the_upload_can_be_repeated_ten_times() {
    let mut local = Local::new();
    let first = local.add("", "primero.txt", 1000);
    let second = local.add("", "segundo ñ.bin", 70_000);
    let empty = local.add("", "vacío", 0);
    let mut wire = Wire::with_files();
    wire.start();
    for round in 0..10u32 {
        // Unas veces lo mismo, otras otra cosa; el remoto bloquea al pegar
        // y unas veces desbloquea y otras no (Windows no siempre lo hace).
        let (paths, names): (Vec<PathBuf>, Vec<&str>) = if round % 2 == 0 {
            (
                vec![first.clone(), empty.clone()],
                vec!["primero.txt", "vacío"],
            )
        } else {
            (vec![second.clone()], vec!["segundo ñ.bin"])
        };
        let text = (round % 3 != 0).then_some("texto de siempre");
        wire.offer(paths, text);
        wire.ctrl_v(text);
        let pasted = wire.paste(
            names.len(),
            Paste {
                lock: Some(500 + round),
                unlock: round % 4 == 1,
                chunk: 4096,
                ..Paste::default()
            },
        );
        check(&pasted, &local, &names);
    }
    // Los bloqueos no desbloqueados siguen sirviendo lo suyo, acotados.
    assert!(wire.clip.locked.len() <= ironrdp_cliprdr::MAX_LOCKED_FILE_LISTS);
    assert!(!wire.clip.locked.contains_key(&501));
    let old = wire.ask_contents(FileContentsRequest {
        stream_id: 90_000,
        index: 0,
        flags: FileContentsFlags::SIZE,
        position: 0,
        requested_size: 8,
        data_id: Some(500),
    });
    assert_eq!(old, Some(1000u64.to_le_bytes().to_vec()));
}

#[test]
fn windows_quirks_do_not_break_the_upload() {
    let mut local = Local::new();
    let a = local.add("", "a.bin", 300_000);
    let b = local.add("", "b.bin", 200_000);
    let c = local.add("", "c.bin", 50_000);

    // Pide los datos antes que la lista.
    let mut wire = Wire::with_files();
    wire.start();
    wire.offer(vec![a.clone(), b.clone()], None);
    let pasted = wire.paste(
        2,
        Paste {
            list_first: false,
            ..Paste::default()
        },
    );
    assert_eq!(pasted["#0"], local.files["a.bin"]);
    assert_eq!(pasted["#1"], local.files["b.bin"]);

    // En el remoto se copia otra cosa a mitad de pegar: lo que se estaba
    // pegando se sigue sirviendo, con bloqueo…
    wire.offer(vec![a.clone()], None);
    let half = wire.paste(
        1,
        Paste {
            lock: Some(77),
            stop_after: Some(100_000),
            ..Paste::default()
        },
    );
    assert_eq!(half["a.bin"].len(), 128 * 1024);
    wire.remote_copy(&[ClipboardFormatId::CF_UNICODETEXT]);
    let rest = wire.ask_contents(FileContentsRequest {
        stream_id: 91_000,
        index: 0,
        flags: FileContentsFlags::RANGE,
        position: 128 * 1024,
        requested_size: 300_000 - 128 * 1024,
        data_id: Some(77),
    });
    assert_eq!(rest.as_deref(), Some(&local.files["a.bin"][128 * 1024..]));
    // …y sin él (un servidor que no bloquea).
    let mut no_locks = Wire::with_server_flags(
        ClipboardGeneralCapabilityFlags::USE_LONG_FORMAT_NAMES
            | ClipboardGeneralCapabilityFlags::STREAM_FILECLIP_ENABLED
            | ClipboardGeneralCapabilityFlags::FILECLIP_NO_FILE_PATHS
            | ClipboardGeneralCapabilityFlags::HUGE_FILE_SUPPORT_ENABLED,
    );
    no_locks.start();
    no_locks.offer(vec![b.clone()], None);
    assert!(no_locks.server_locks.is_empty());
    no_locks.paste(
        1,
        Paste {
            stop_after: Some(1),
            ..Paste::default()
        },
    );
    no_locks.remote_copy(&[ClipboardFormatId::CF_UNICODETEXT]);
    let rest = no_locks.ask_contents(FileContentsRequest {
        stream_id: 92_000,
        index: 0,
        flags: FileContentsFlags::RANGE,
        position: 64 * 1024,
        requested_size: 1000,
        data_id: None,
    });
    assert_eq!(
        rest.as_deref(),
        Some(&local.files["b.bin"][64 * 1024..64 * 1024 + 1000])
    );

    // Un pegado que se cancela a medias (el remoto desbloquea y deja de
    // pedir) no estorba al siguiente, de otros ficheros.
    wire.offer(vec![b.clone()], Some("x"));
    wire.ctrl_v(Some("x"));
    wire.paste(
        1,
        Paste {
            lock: Some(88),
            unlock: true,
            stop_after: Some(1),
            ..Paste::default()
        },
    );
    wire.offer(vec![c.clone()], Some("x"));
    wire.ctrl_v(Some("x"));
    let pasted = wire.paste(
        1,
        Paste {
            lock: Some(89),
            ..Paste::default()
        },
    );
    check(&pasted, &local, &["c.bin"]);
    // El bloqueo de lo cancelado ya no sirve nada (ni lo de ahora).
    assert!(!wire.clip.locked.contains_key(&88));

    // Copiar en este equipo un texto nuevo entre ofrecer y pegar: el
    // remoto ya tiene el texto, no los ficheros (es lo que se ha pedido)…
    wire.offer(vec![a.clone()], Some("antes"));
    assert!(wire.local_copy("otro texto"));
    let request = wire.ask_contents(FileContentsRequest {
        stream_id: 93_000,
        index: 0,
        flags: FileContentsFlags::SIZE,
        position: 0,
        requested_size: 8,
        data_id: None,
    });
    assert_eq!(request, None);
    // …salvo lo que el remoto ya tenía bloqueado.
    let locked = wire.ask_contents(FileContentsRequest {
        stream_id: 93_001,
        index: 0,
        flags: FileContentsFlags::SIZE,
        position: 0,
        requested_size: 8,
        data_id: Some(89),
    });
    assert_eq!(locked, Some(50_000u64.to_le_bytes().to_vec()));
}

#[test]
fn repeated_names_are_renamed() {
    let mut local = Local::new();
    // Dos «doble.txt» de carpetas distintas y uno que solo cambia en las
    // mayúsculas: en Windows serían el mismo fichero.
    let one = local.add("x", "doble.txt", 10);
    let two = local.add("y", "doble.txt", 20);
    let three = local.add("z", "DOBLE.txt", 30);
    let mut wire = Wire::with_files();
    wire.start();
    wire.offer(vec![one, two, three], None);
    let pasted = wire.paste(3, Paste::default());
    let sizes: Vec<(&str, usize)> = pasted.iter().map(|(n, d)| (n.as_str(), d.len())).collect();
    assert_eq!(
        sizes,
        [
            ("DOBLE (3).txt", 30),
            ("doble (2).txt", 20),
            ("doble.txt", 10)
        ]
    );
}

/// Un nombre que cabe en caracteres pero no en las 259 unidades UTF-16 del
/// protocolo (cada emoji ocupa dos) no se ofrece: antes llegaba a la lista
/// y, al pegar, IronRDP no podía codificarla y la sesión entera fallaba.
#[cfg(unix)]
#[test]
fn names_that_do_not_fit_in_utf16_are_left_out() {
    let mut local = Local::new();
    let emoji = "😀".repeat(60);
    // Tres carpetas de 60 emojis: 184 caracteres, 364 unidades UTF-16.
    local.add(&format!("{emoji}/{emoji}/{emoji}"), "f", 1);
    // Dos: 243 unidades, cabe.
    local.add(&format!("{emoji}/{emoji}"), "g", 2);
    let mut wire = Wire::with_files();
    wire.start();
    wire.order(FileOrder::Offer {
        paths: vec![local.path(&emoji)],
        local_text: None,
    });
    let (text, error) = wire.notices().last().cloned().unwrap();
    assert!(!error && text.contains("Se han dejado fuera 1"), "{text}");
    // La carpeta, la de dentro y «g»: la lista se codifica y se pega.
    let pasted = wire.paste(3, Paste::default());
    assert_eq!(pasted.len(), 1);
    assert_eq!(pasted[&format!("{emoji}\\{emoji}\\g")], local.files["g"]);
}
