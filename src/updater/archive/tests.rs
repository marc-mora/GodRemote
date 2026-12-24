use std::io::Write;
use std::path::Path;
use std::process::Command;

use flate2::Compression;
use flate2::write::{DeflateEncoder, GzEncoder};

use super::*;

const NAME: &str = "GodRemote";

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut gz = GzEncoder::new(Vec::new(), Compression::fast());
    gz.write_all(data).unwrap();
    gz.finish().unwrap()
}

/// Una entrada de tar en el formato «ustar».
pub fn entry(name: &str, class: u8, body: &[u8]) -> Vec<u8> {
    let mut header = vec![0u8; BLOCK];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..108].copy_from_slice(b"0000755\0");
    header[124..136].copy_from_slice(format!("{:011o}\0", body.len()).as_bytes());
    header[148..156].copy_from_slice(b"        ");
    header[156] = class;
    header[257..263].copy_from_slice(b"ustar\0");
    let sum: u32 = header.iter().map(|b| u32::from(*b)).sum();
    header[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    header.extend_from_slice(body);
    header.resize(header.len().div_ceil(BLOCK) * BLOCK, 0);
    header
}

/// Un registro de una cabecera pax: lleva delante lo que mide, él incluido.
fn pax(key: &str, value: &str) -> Vec<u8> {
    let rest = format!(" {key}={value}\n");
    let mut length = rest.len();
    while format!("{length}{rest}").len() != length {
        length += 1;
    }
    format!("{length}{rest}").into_bytes()
}

pub fn tar(entries: &[Vec<u8>]) -> Vec<u8> {
    let mut out = entries.concat();
    out.resize(out.len() + 2 * BLOCK, 0);
    gzip(&out)
}

#[test]
fn the_program_comes_out_of_a_tar() {
    let body = b"el programa".repeat(100);
    let good = tar(&[
        entry("./", b'5', b""),
        entry("./LEEME.md", b'0', b"el manual"),
        entry("./GodRemote", b'0', &body),
        entry("./LICENSE", b'0', b"la licencia"),
    ]);
    assert_eq!(from_tar_gz(&good, NAME).unwrap(), body);
    // Con el nombre en una cabecera larga, de las de GNU o de las pax.
    let long = tar(&[
        entry("././@LongLink", b'L', b"./GodRemote\0"),
        entry("cortado", b'0', &body),
    ]);
    assert_eq!(from_tar_gz(&long, NAME).unwrap(), body);
    let records = [pax("mtime", "1.5"), pax("path", "./GodRemote")].concat();
    let extended = tar(&[
        entry("PaxHeader", b'x', &records),
        entry("cortado", b'0', &body),
    ]);
    assert_eq!(from_tar_gz(&extended, NAME).unwrap(), body);
    // Las que valen para todo se saltan, y lo de una entrada no pasa a la
    // siguiente.
    let renamed = tar(&[
        entry("pax_global_header", b'g', &pax("comment", "nada")),
        entry("PaxHeader", b'x', &pax("path", "otro")),
        entry("GodRemote", b'0', b"este se llama otro"),
        entry("GodRemote", b'0', &body),
    ]);
    assert_eq!(from_tar_gz(&renamed, NAME).unwrap(), body);
}

#[test]
fn a_tar_with_something_odd_is_refused() {
    let refused = |entries: &[Vec<u8>], why: &str| {
        let error = from_tar_gz(&tar(entries), NAME).unwrap_err();
        assert!(error.contains(why), "{why}: {error}");
    };
    // No está, o está en otra carpeta.
    refused(&[entry("./LEEME.md", b'0', b"x")], "no está");
    refused(&[entry("./otra/GodRemote", b'0', b"x")], "no está");
    refused(&[entry("../GodRemote", b'0', b"x")], "no está");
    // Está, pero es un enlace o una carpeta.
    for class in *b"1256" {
        refused(&[entry("./GodRemote", class, b"")], "no es un fichero");
    }
    refused(&[entry("./GodRemote", b'0', b"")], "no es un fichero");
    refused(
        &[
            entry("./GodRemote", b'0', b"uno"),
            entry("GodRemote", b'0', b"otro"),
        ],
        "dos veces",
    );
    // Una cabecera tocada, o un número imposible.
    let mut touched = entry("./GodRemote", b'0', b"x");
    touched[0] ^= 1;
    refused(&[touched], "suma");
    let mut huge = entry("./GodRemote", b'0', b"x");
    huge[124] = 0x80;
    let sum: u32 = huge[..BLOCK]
        .iter()
        .enumerate()
        .map(|(at, b)| u32::from(if (148..156).contains(&at) { b' ' } else { *b }))
        .sum();
    huge[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    refused(&[huge], "tamaño");

    refused(
        &[
            entry("PaxHeader", b'x', b"999 path=GodRemote\n"),
            entry("cortado", b'0', b"x"),
        ],
        "pax",
    );

    // Cortado, sin el final, o que no es un gzip.
    let good = tar(&[entry("./GodRemote", b'0', &b"x".repeat(5000))]);
    assert!(from_tar_gz(&good[..good.len() / 2], NAME).is_err());
    assert!(from_tar_gz(&good[..good.len() - 1], NAME).is_err());
    assert!(from_tar_gz(&gzip(&entry("./GodRemote", b'0', b"x")), NAME).is_err());
    assert!(from_tar_gz(b"esto no es un tar", NAME).is_err());
    assert!(from_tar_gz(b"", NAME).is_err());
}

/// Un zip con estas entradas: nombre, método, datos ya comprimidos, y el
/// tamaño y la suma que dice tener.
fn zip(entries: &[(&str, u16, Vec<u8>, u32, u32)], comment: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut index = Vec::new();
    for (name, method, packed, size, crc) in entries {
        let local = out.len() as u32;
        out.extend_from_slice(b"PK\x03\x04");
        // (Con los tamaños en blanco, como quien escribe sin volver atrás.)
        out.extend_from_slice(&[20, 0, 8, 0]);
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0; 16]);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&3u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(b"xyz");
        out.extend_from_slice(packed);

        index.extend_from_slice(b"PK\x01\x02");
        index.extend_from_slice(&[20, 0, 20, 0, 8, 0]);
        index.extend_from_slice(&method.to_le_bytes());
        index.extend_from_slice(&[0; 4]);
        index.extend_from_slice(&crc.to_le_bytes());
        index.extend_from_slice(&(packed.len() as u32).to_le_bytes());
        index.extend_from_slice(&size.to_le_bytes());
        index.extend_from_slice(&(name.len() as u16).to_le_bytes());
        index.extend_from_slice(&[0; 12]);
        index.extend_from_slice(&local.to_le_bytes());
        index.extend_from_slice(name.as_bytes());
    }
    let start = out.len() as u32;
    let length = index.len() as u32;
    out.extend_from_slice(&index);
    out.extend_from_slice(b"PK\x05\x06\0\0\0\0");
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&length.to_le_bytes());
    out.extend_from_slice(&start.to_le_bytes());
    out.extend_from_slice(&(comment.len() as u16).to_le_bytes());
    out.extend_from_slice(comment);
    out
}

fn crc(data: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(data);
    crc.sum()
}

fn deflated(name: &'static str, body: &[u8]) -> (&'static str, u16, Vec<u8>, u32, u32) {
    let mut out = DeflateEncoder::new(Vec::new(), Compression::fast());
    out.write_all(body).unwrap();
    (name, 8, out.finish().unwrap(), body.len() as u32, crc(body))
}

fn stored(name: &'static str, body: &[u8]) -> (&'static str, u16, Vec<u8>, u32, u32) {
    (name, 0, body.to_vec(), body.len() as u32, crc(body))
}

#[test]
fn the_program_comes_out_of_a_zip() {
    let body = b"el programa".repeat(100);
    for one in [
        deflated("GodRemote.exe", &body),
        stored("GodRemote.exe", &body),
    ] {
        let data = zip(
            &[
                stored("LEEME.md", b"el manual"),
                one,
                stored("LICENSE.txt", b"x"),
            ],
            b"",
        );
        assert_eq!(from_zip(&data, "GodRemote.exe").unwrap(), body);
    }
    // Con un comentario al final, y con el «./» de otros programas.
    let data = zip(
        &[deflated("./GodRemote.exe", &body)],
        b"PK\x05\x06 un comentario",
    );
    assert_eq!(from_zip(&data, "GodRemote.exe").unwrap(), body);
}

#[test]
fn a_zip_with_something_odd_is_refused() {
    let body = b"el programa".repeat(100);
    let refused = |data: &[u8], why: &str| {
        let error = from_zip(data, "GodRemote.exe").unwrap_err();
        assert!(error.contains(why), "{why}: {error}");
    };
    let good = zip(&[deflated("GodRemote.exe", &body)], b"");
    refused(&zip(&[stored("LEEME.md", b"x")], b""), "no está");
    refused(&zip(&[stored("bin/GodRemote.exe", b"x")], b""), "no está");
    refused(
        &zip(&[stored("GodRemote.exe", b"")], b""),
        "no es un fichero",
    );
    refused(
        &zip(
            &[stored("GodRemote.exe", b"a"), stored("GodRemote.exe", b"b")],
            b"",
        ),
        "dos veces",
    );
    // Lo que sale no es lo que dice el índice: otra suma, más o menos bytes.
    let (name, method, packed, size, sum) = deflated("GodRemote.exe", &body);
    for (size, sum) in [(size, sum ^ 1), (size - 1, sum), (size + 1, sum), (1, sum)] {
        refused(
            &zip(&[(name, method, packed.clone(), size, sum)], b""),
            "estropeado",
        );
    }
    // Un método que no se conoce, cifrado o de los de más de 4 GB.
    refused(
        &zip(&[(name, 14, packed.clone(), size, sum)], b""),
        "método 14",
    );
    refused(
        &zip(&[(name, 8, packed.clone(), u32::MAX, sum)], b""),
        "no se puede leer",
    );
    let mut encrypted = good.clone();
    let at = encrypted
        .windows(4)
        .position(|w| w == b"PK\x01\x02")
        .unwrap();
    encrypted[at + 8] |= 1;
    refused(&encrypted, "no se puede leer");
    // Cortado, o que no es un zip.
    refused(&good[..good.len() - 1], "índice");
    refused(&good[good.len() - 30..], "índice");
    refused(b"esto no es un zip", "índice");
    refused(b"", "índice");
    // Un índice que lleva fuera del fichero.
    let mut lost = good.clone();
    let end = lost.len() - 22;
    lost[end + 16..end + 20].copy_from_slice(&u32::MAX.to_le_bytes());
    refused(&lost, "índice");
}

fn run(dir: &Path, program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .current_dir(dir)
        .args(args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// Los paquetes hechos como en `empaquetado/empaquetar.sh`, con el `tar` y
/// el `zip` del sistema: es lo que se va a encontrar de verdad.
#[test]
fn it_opens_what_the_packaging_tools_write() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("paquete");
    std::fs::create_dir(&folder).unwrap();
    let body: Vec<u8> = (0..300_000u32)
        .flat_map(|n| (n * 7).to_le_bytes())
        .collect();
    for (name, body) in [
        ("GodRemote", body.as_slice()),
        ("GodRemote.exe", body.as_slice()),
        ("LEEME.md", b"manual".as_slice()),
        ("LICENSE", b"licencia".as_slice()),
    ] {
        std::fs::write(folder.join(name), body).unwrap();
    }
    if run(
        dir.path(),
        "tar",
        &["-C", "paquete", "-czf", "p.tar.gz", "."],
    ) {
        let data = std::fs::read(dir.path().join("p.tar.gz")).unwrap();
        assert!(from_tar_gz(&data, NAME).unwrap() == body, "tar del sistema");
    } else {
        eprintln!("OMITIDA: no hay tar");
    }
    for (program, args) in [
        ("zip", ["-q", "-r", "../p.zip", "."].as_slice()),
        ("7z", ["a", "-tzip", "../p7.zip", "."].as_slice()),
    ] {
        if run(&folder, program, args) {
            let file = args.iter().find(|a| a.starts_with("../")).unwrap();
            let data = std::fs::read(folder.join(file)).unwrap();
            assert!(
                from_zip(&data, "GodRemote.exe").unwrap() == body,
                "{program}"
            );
        } else {
            eprintln!("OMITIDA: no hay {program}");
        }
    }
}

/// Paquetes de verdad, bajados a mano de la página de versiones: su ruta en
/// `GODREMOTE_PRUEBA_PAQUETE` (varias, separadas por comas).
#[test]
fn it_opens_a_published_package() {
    let Ok(files) = std::env::var("GODREMOTE_PRUEBA_PAQUETE") else {
        return;
    };
    for file in files.split(',') {
        let data = std::fs::read(file).unwrap();
        let program = if file.ends_with(".zip") {
            from_zip(&data, "GodRemote.exe").unwrap()
        } else {
            from_tar_gz(&data, NAME).unwrap()
        };
        println!("{file}: {} bytes", program.len());
        let magic: &[&[u8]] = &[b"\x7fELF", b"MZ", b"\xca\xfe\xba\xbe"];
        assert!(magic.iter().any(|m| program.starts_with(m)), "{file}");
    }
}
