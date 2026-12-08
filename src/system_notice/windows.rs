//! Avisos del escritorio en Windows: el globo del área de notificación
//! (`Shell_NotifyIcon` con `NIF_INFO`), que desde Windows 10 el sistema
//! enseña como una notificación de verdad y guarda en el centro de
//! actividades.
//!
//! No se usa la vía «buena» (`ToastNotificationManager`, WinRT) porque una
//! aplicación sin empaquetar necesita para ella un identificador de
//! aplicación (AppUserModelID) registrado en un acceso directo del menú
//! Inicio: habría que tocar el empaquetado y el instalador. El globo no
//! necesita nada de eso, lleva el icono de GodRemote y se puede pulsar.
//!
//! Todo esto vive en un hilo propio con su ventana oculta (de solo
//! mensajes) y su bucle de mensajes: así la pulsación del aviso llega a
//! GodRemote sin tocar la ventana de la aplicación. Aquí no se ha podido
//! probar: el entorno de desarrollo es Linux (solo se comprueba que
//! compila para Windows).

use std::collections::VecDeque;
use std::sync::atomic::{AtomicI64, AtomicIsize, Ordering};
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_TIP, NIIF_INFO, NIM_ADD, NIM_DELETE, NIM_MODIFY,
    NIN_BALLOONHIDE, NIN_BALLOONTIMEOUT, NIN_BALLOONUSERCLICK, NOTIFYICONDATAW, Shell_NotifyIconW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, IDI_APPLICATION,
    LoadIconW, MSG, PostMessageW, RegisterClassW, TranslateMessage, WM_APP, WNDCLASSW,
    WS_OVERLAPPED,
};

/// Mensaje con el que el área de notificación nos habla.
const WM_ICON: u32 = WM_APP + 1;
/// Mensaje con el que se le pide al hilo que enseñe el siguiente aviso.
const WM_NEXT: u32 = WM_APP + 2;
/// Identificador del icono dentro de nuestra ventana (solo hay uno).
const ICON_ID: u32 = 1;
/// Identificador del icono de GodRemote en el ejecutable (lo pone
/// `winresource`, que numera desde 1).
const APP_ICON: u16 = 1;
/// Avisos que esperan turno, como mucho.
const MAX_QUEUED: usize = 8;
/// Lo que se espera a que el hilo tenga su ventana lista.
const START_WAIT: Duration = Duration::from_secs(5);

/// La ventana oculta del hilo, cuando ya existe (0 = todavía no).
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// La pestaña del aviso que está a la vista (-1 = ninguna).
static SHOWN_TAB: AtomicI64 = AtomicI64::new(-1);

struct Item {
    title: Vec<u16>,
    body: Vec<u16>,
    tab: Option<u64>,
}

fn queue() -> MutexGuard<'static, VecDeque<Item>> {
    static QUEUE: OnceLock<Mutex<VecDeque<Item>>> = OnceLock::new();
    QUEUE
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub(super) fn available() -> bool {
    // El área de notificación está en cualquier Windows con sesión gráfica.
    true
}

pub(super) fn send(title: &str, body: &str, tab: Option<u64>) {
    if !started() {
        return;
    }
    {
        let mut queue = queue();
        queue.push_back(Item {
            title: wide(title),
            body: wide(body),
            tab,
        });
        while queue.len() > MAX_QUEUED {
            queue.pop_front();
        }
    }
    // La ventana tarda un momento en existir la primera vez.
    let deadline = Instant::now() + START_WAIT;
    loop {
        let window = WINDOW.load(Ordering::Acquire);
        if window != 0 {
            // SAFETY: `window` es la ventana que creó el hilo de los avisos
            // y sigue viva mientras el proceso lo esté.
            unsafe { PostMessageW(window as HWND, WM_NEXT, 0, 0) };
            return;
        }
        if Instant::now() >= deadline {
            // Se queda en la cola: lo enseñará el siguiente aviso.
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Arranca el hilo de los avisos la primera vez.
fn started() -> bool {
    static STARTED: OnceLock<bool> = OnceLock::new();
    *STARTED.get_or_init(|| {
        std::thread::Builder::new()
            .name("godremote-avisos".into())
            .spawn(run)
            .is_ok()
    })
}

/// El hilo: crea la ventana oculta y atiende sus mensajes.
fn run() {
    let class = wide("GodRemoteAvisos");
    // SAFETY: se registra una clase con sus campos a cero salvo los que se
    // rellenan, y se crea con ella una ventana de solo mensajes. Todos los
    // punteros apuntan a datos vivos durante la llamada.
    let window = unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(window_proc);
        wc.hInstance = instance;
        wc.lpszClassName = class.as_ptr();
        // Una clase repetida (no debería: esto se hace una vez) no impide
        // crear la ventana.
        RegisterClassW(&wc);
        CreateWindowExW(
            0,
            class.as_ptr(),
            class.as_ptr(),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    };
    if window.is_null() {
        return;
    }
    WINDOW.store(window as isize, Ordering::Release);
    // Por si ya había avisos esperando antes de que existiera la ventana.
    show_next(window);
    // SAFETY: el bucle de mensajes de esta ventana, en su propio hilo.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

/// Lo que hace la ventana oculta. No puede entrar en pánico: lo llama
/// Windows.
unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_NEXT => {
            show_next(window);
            0
        }
        WM_ICON => {
            match lparam as u32 {
                NIN_BALLOONUSERCLICK => {
                    let tab = SHOWN_TAB.swap(-1, Ordering::AcqRel);
                    hide(window);
                    super::activated(u64::try_from(tab).ok());
                }
                NIN_BALLOONTIMEOUT | NIN_BALLOONHIDE => hide(window),
                _ => {}
            }
            0
        }
        // SAFETY: lo que no es nuestro, al tratamiento de siempre.
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// Enseña el siguiente aviso de la cola, si hay alguno.
fn show_next(window: HWND) {
    let Some(item) = queue().pop_front() else {
        return;
    };
    SHOWN_TAB.store(
        item.tab
            .and_then(|tab| i64::try_from(tab).ok())
            .unwrap_or(-1),
        Ordering::Release,
    );
    let mut data = icon_data(window);
    data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP | NIF_INFO;
    data.uCallbackMessage = WM_ICON;
    // SAFETY: el icono es del ejecutable (o el genérico del sistema).
    data.hIcon = unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let icon = LoadIconW(instance, APP_ICON as usize as *const u16);
        if icon.is_null() {
            LoadIconW(std::ptr::null_mut(), IDI_APPLICATION)
        } else {
            icon
        }
    };
    copy(&mut data.szTip, &wide(super::APP_NAME));
    copy(&mut data.szInfoTitle, &item.title);
    copy(&mut data.szInfo, &item.body);
    data.dwInfoFlags = NIIF_INFO;
    // SAFETY: `data` está relleno y vivo durante las dos llamadas. Si el
    // icono ya estaba puesto, `NIM_ADD` falla y vale con modificarlo.
    unsafe {
        if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
            Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }
}

/// Quita el icono del área de notificación (el aviso ya se ha ido).
fn hide(window: HWND) {
    let data = icon_data(window);
    // SAFETY: `data` identifica nuestro icono y vive durante la llamada.
    unsafe { Shell_NotifyIconW(NIM_DELETE, &data) };
}

fn icon_data(window: HWND) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = window;
    data.uID = ICON_ID;
    data
}

/// Un texto como cadena de Windows, terminada en cero.
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Copia una cadena en un campo de tamaño fijo, recortándola si no cabe y
/// dejando siempre el cero final.
fn copy(field: &mut [u16], text: &[u16]) {
    let room = field.len().saturating_sub(1);
    let len = text.iter().position(|c| *c == 0).unwrap_or(text.len());
    let len = len.min(room);
    field[..len].copy_from_slice(&text[..len]);
    field[len] = 0;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fields_keep_their_final_zero() {
        let mut field = [9u16; 5];
        copy(&mut field, &wide("ab"));
        assert_eq!(field, [b'a' as u16, b'b' as u16, 0, 9, 9]);
        // Lo que no cabe se recorta, con su cero.
        copy(&mut field, &wide("abcdefgh"));
        assert_eq!(
            &field[..4],
            &[b'a' as u16, b'b' as u16, b'c' as u16, b'd' as u16]
        );
        assert_eq!(field[4], 0);
    }
}
