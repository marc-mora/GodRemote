//! El orden de lo que pasa al abrir GodRemote. Varias cosas quieren salir a
//! la vez, y cada una espera a las de antes:
//!
//! 1. el diálogo del baúl (los equipos guardados usan sus secretos);
//! 2. las pestañas de la última vez o el espacio de trabajo del arranque;
//! 3. los destinos que llegan de fuera (la línea de órdenes, un enlace), con
//!    las preguntas que hagan al conectar (véase `launch_view`);
//! 4. lo que solo informa: las novedades de una versión y la felicitación de
//!    estas fechas. No le quitan el sitio a nada de lo anterior.
//!
//! Todo lo que se añada al arranque pregunta aquí si le toca, en lugar de
//! mirar por su cuenta en qué anda la aplicación.

use super::App;

impl App {
    /// Los pasos 1 y 2 están hechos: el baúl ya se ha contestado y no queda
    /// nada de la última vez por abrir (ni se está preguntando si salir).
    pub(super) fn startup_opened(&self) -> bool {
        self.vault_dialog.is_none()
            && self.pending_restore.is_none()
            && self.pending_quit.is_none()
            && !self.workspaces_busy()
    }

    /// Lo que va con su reloj (las copias programadas y los ficheros vigilados)
    /// espera a eso, pero solo al abrir. Si el baúl se pide más tarde, sigue:
    /// puede que no haya nadie delante para contestar.
    pub(super) fn clocks_started(&mut self) -> bool {
        self.clocks_started |= self.startup_opened();
        self.clocks_started
    }

    /// Y el 3: no queda nada por abrir y nadie espera una respuesta. A
    /// partir de aquí puede salir lo que solo informa. En la prueba de
    /// arranque (`GODREMOTE_CAPTURA`), nunca: su captura enseña la ventana
    /// limpia, sea el día que sea.
    pub(super) fn startup_settled(&self) -> bool {
        self.probe.is_none()
            && self.startup_opened()
            && self.launch.idle()
            && self.prompts.is_empty()
            && self.rdp_prompt.is_none()
    }
}
