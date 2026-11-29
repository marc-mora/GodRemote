//! Sonido del equipo remoto (canal RDPSND) por la salida de audio de este
//! equipo.
//!
//! IronRDP negocia el formato con el servidor y entrega cada bloque de audio
//! a [`RemoteSound`], que lo decodifica a PCM de 16 bits (con los códecs de
//! `ironrdp-rdpsnd`: PCM, G.711 y ADPCM), lo adapta a los canales y a la
//! frecuencia de la salida y lo deja en una cola ([`Sink`]). La vacía, a su
//! ritmo, el hilo de la salida de audio ([`Output`], sobre cpal), con el
//! control de reproducción de IronRDP: acumula un poco antes de sonar,
//! corrige la deriva entre los dos relojes y descarta el retraso que se
//! acumule tras un corte de la red.
//!
//! Sin salida de audio (un servidor, el CI…), [`Output::open`] falla con un
//! mensaje: se avisa una vez y la sesión sigue sin sonido.
//!
//! El sonido llega por el canal estático RDPSND o, con Windows 8 y
//! posteriores, por los dinámicos AUDIO_PLAYBACK_DVC y
//! AUDIO_PLAYBACK_LOSSY_DVC ([`dynamic_channels`]); el servidor elige.
//!
//! Para depurar (y para probar contra servidores reales donde no hay
//! altavoces), con `GODREMOTE_RDP_SONIDO_WAV=fichero.wav` el sonido se
//! guarda en ese fichero ([`WavFile`]) en vez de sonar. Con
//! `GODREMOTE_RDP_TRACE` se anota lo que llega por los canales de sonido
//! (y por RDPDR, que Windows quiere junto a RDPSND).

use std::borrow::Cow;
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use ironrdp_dvc::{DrdynvcClient, DvcClientProcessor, DvcMessage, DvcProcessor};
use ironrdp_pdu::PduResult;
use ironrdp_pdu::gcc::{ChannelName, ChannelOptions};
use ironrdp_rdpsnd::client::{RdpsndClientHandler, RdpsndDvc, RdpsndDvcState};
use ironrdp_rdpsnd::codec::AudioDecoder;
use ironrdp_rdpsnd::pdu::{AudioFormat, AudioFormatFlags, PitchPdu, VolumePdu, WaveFormat};
use ironrdp_rdpsnd::playout::{Period, PlayoutController, stretch};
use ironrdp_svc::{CompressionCondition, SvcClientProcessor, SvcMessage, SvcProcessor};

use crate::i18n::tr;
use crate::trf;

/// Audio que se acumula antes de empezar a sonar (contra los saltos de la
/// red).
const TARGET_LATENCY: Duration = Duration::from_millis(120);
/// Lo más que se guarda en la cola: lo que sobre (lo más antiguo) se tira.
const MAX_QUEUED: Duration = Duration::from_secs(2);
/// Lo que se espera a que se abra la salida de audio.
const OPEN_TIMEOUT: Duration = Duration::from_secs(5);
/// Canales y frecuencias razonables (lo demás que anuncie un servidor se
/// descarta).
const MAX_CHANNELS: u16 = 8;
const RATES: std::ops::RangeInclusive<u32> = 8_000..=192_000;

/// Canales y frecuencia de una salida.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Layout {
    pub(super) rate: u32,
    pub(super) channels: u16,
}

/// Destino de las muestras ya decodificadas y en la disposición de
/// [`Sink::layout`]: la salida de audio de verdad o, en las pruebas, una
/// memoria.
pub(super) trait Sink: Send + Sync + std::fmt::Debug {
    fn layout(&self) -> Layout;
    /// Añade muestras intercaladas.
    fn push(&self, samples: &[i16]);
    /// Volumen que pide el servidor, de 0 a 1 por canal (izquierdo, derecho).
    fn set_gain(&self, _left: f32, _right: f32) {}
    /// Audio en cola, aún por sonar.
    fn queued(&self) -> Duration {
        Duration::ZERO
    }
    /// Se tira lo que quede por sonar.
    fn clear(&self) {}
}

/// Lo compartido entre la sesión (que añade muestras) y la salida (que las
/// consume).
#[derive(Debug)]
struct Shared {
    queue: VecDeque<i16>,
    gain: [f32; 2],
}

/// La salida de audio predeterminada de este equipo.
#[derive(Debug)]
pub(super) struct Output {
    layout: Layout,
    shared: Arc<Mutex<Shared>>,
    /// Al soltarlo termina el hilo de la salida, y con él el sonido.
    _stop: std::sync::mpsc::Sender<()>,
}

fn lock(shared: &Mutex<Shared>) -> MutexGuard<'_, Shared> {
    shared
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Output {
    /// Abre la salida predeterminada. El error, ya traducido, dice por qué no
    /// se pudo.
    pub(super) fn open() -> Result<Self, String> {
        let shared = Arc::new(Mutex::new(Shared {
            queue: VecDeque::new(),
            gain: [1.0, 1.0],
        }));
        let (ready_tx, ready_rx) = std::sync::mpsc::channel();
        let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
        let thread_shared = shared.clone();
        // (La salida vive en su propio hilo: en algunos sistemas no se puede
        // mover de uno a otro.)
        std::thread::Builder::new()
            .name("godremote-audio".into())
            .spawn(move || match start_stream(thread_shared) {
                Ok((stream, layout)) => {
                    let _ = ready_tx.send(Ok(layout));
                    // Hasta que se suelte la salida (o el remitente).
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(error) => {
                    let _ = ready_tx.send(Err(error));
                }
            })
            .map_err(|e| e.to_string())?;
        let layout = ready_rx
            .recv_timeout(OPEN_TIMEOUT)
            .map_err(|_| tr("la salida de audio no respondió").to_string())??;
        Ok(Self {
            layout,
            shared,
            _stop: stop_tx,
        })
    }
}

impl Sink for Output {
    fn layout(&self) -> Layout {
        self.layout
    }

    fn push(&self, samples: &[i16]) {
        let mut shared = lock(&self.shared);
        shared.queue.extend(samples);
        let max = frames_in(MAX_QUEUED, self.layout.rate) * usize::from(self.layout.channels);
        let excess = shared.queue.len().saturating_sub(max);
        shared.queue.drain(..excess);
    }

    fn set_gain(&self, left: f32, right: f32) {
        lock(&self.shared).gain = [left, right];
    }

    fn queued(&self) -> Duration {
        let samples = lock(&self.shared).queue.len();
        let frames = samples / usize::from(self.layout.channels.max(1));
        Duration::from_secs_f64(frames as f64 / f64::from(self.layout.rate.max(1)))
    }

    fn clear(&self) {
        lock(&self.shared).queue.clear();
    }
}

/// Variable de entorno con la que el sonido se guarda en un WAV.
pub(super) const WAV_ENV: &str = "GODREMOTE_RDP_SONIDO_WAV";
/// Lo más que se guarda en ese WAV (unos 10 minutos a 48 kHz en estéreo).
const MAX_WAV_BYTES: u32 = 115_200_000;

/// El sonido del remoto, guardado en un fichero WAV (PCM de 16 bits, 48 kHz,
/// estéreo) en vez de sonar. La cabecera se mantiene al día en cada bloque:
/// el fichero vale aunque la sesión acabe de golpe.
#[derive(Debug)]
pub(super) struct WavFile {
    file: Mutex<(std::fs::File, u32)>,
}

impl WavFile {
    const LAYOUT: Layout = Layout {
        rate: 48_000,
        channels: 2,
    };

    pub(super) fn create(path: &std::path::Path) -> Result<Self, String> {
        let mut file = std::fs::File::create(path).map_err(|e| e.to_string())?;
        std::io::Write::write_all(&mut file, &wav_header(Self::LAYOUT, 0))
            .map_err(|e| e.to_string())?;
        Ok(Self {
            file: Mutex::new((file, 0)),
        })
    }
}

/// Cabecera de un WAV PCM de 16 bits con `data_len` bytes de muestras.
fn wav_header(layout: Layout, data_len: u32) -> Vec<u8> {
    let channels = layout.channels;
    let block = channels * 2;
    let mut header = Vec::with_capacity(44);
    header.extend_from_slice(b"RIFF");
    header.extend_from_slice(&(36 + data_len).to_le_bytes());
    header.extend_from_slice(b"WAVEfmt ");
    header.extend_from_slice(&16u32.to_le_bytes());
    header.extend_from_slice(&1u16.to_le_bytes());
    header.extend_from_slice(&channels.to_le_bytes());
    header.extend_from_slice(&layout.rate.to_le_bytes());
    header.extend_from_slice(&(layout.rate * u32::from(block)).to_le_bytes());
    header.extend_from_slice(&block.to_le_bytes());
    header.extend_from_slice(&16u16.to_le_bytes());
    header.extend_from_slice(b"data");
    header.extend_from_slice(&data_len.to_le_bytes());
    header
}

impl Sink for WavFile {
    fn layout(&self) -> Layout {
        Self::LAYOUT
    }

    fn push(&self, samples: &[i16]) {
        use std::io::{Seek, SeekFrom, Write};
        let mut guard = self.file.lock().unwrap_or_else(|e| e.into_inner());
        let (file, written) = &mut *guard;
        let room = (MAX_WAV_BYTES - *written) as usize / 2;
        let bytes: Vec<u8> = samples[..samples.len().min(room)]
            .iter()
            .flat_map(|s| s.to_le_bytes())
            .collect();
        if bytes.is_empty() {
            return;
        }
        let ok = file.seek(SeekFrom::End(0)).is_ok() && file.write_all(&bytes).is_ok();
        if ok {
            *written += bytes.len() as u32;
            let _ = file
                .seek(SeekFrom::Start(0))
                .and_then(|_| file.write_all(&wav_header(Self::LAYOUT, *written)));
        }
    }
}

fn frames_in(duration: Duration, rate: u32) -> usize {
    ironrdp_rdpsnd::playout::frames_in(duration, rate)
}

/// Abre la salida predeterminada y la pone a sonar lo que llegue a la cola.
fn start_stream(shared: Arc<Mutex<Shared>>) -> Result<(cpal::Stream, Layout), String> {
    let host = cpal::default_host();
    let device = host
        .default_output_device()
        .ok_or_else(|| tr("no hay ninguna salida de audio").to_string())?;
    let supported = device.default_output_config().map_err(|e| e.to_string())?;
    let config = supported.config();
    let layout = Layout {
        rate: config.sample_rate,
        channels: config.channels,
    };
    if layout.channels == 0 || !RATES.contains(&layout.rate) {
        return Err(trf!(
            "formato de salida no admitido ({channels} canales a {rate} Hz)",
            channels = layout.channels,
            rate = layout.rate
        ));
    }
    let stream = match supported.sample_format() {
        cpal::SampleFormat::I16 => build::<i16>(&device, config, shared, layout),
        cpal::SampleFormat::I32 => build::<i32>(&device, config, shared, layout),
        cpal::SampleFormat::U16 => build::<u16>(&device, config, shared, layout),
        cpal::SampleFormat::U8 => build::<u8>(&device, config, shared, layout),
        cpal::SampleFormat::F32 => build::<f32>(&device, config, shared, layout),
        cpal::SampleFormat::F64 => build::<f64>(&device, config, shared, layout),
        other => {
            return Err(trf!(
                "formato de muestras no admitido ({format})",
                format = other.to_string()
            ));
        }
    }
    .map_err(|e| e.to_string())?;
    stream.play().map_err(|e| e.to_string())?;
    Ok((stream, layout))
}

/// El flujo de salida para muestras de tipo `T`.
fn build<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    shared: Arc<Mutex<Shared>>,
    layout: Layout,
) -> Result<cpal::Stream, cpal::Error>
where
    T: cpal::SizedSample + cpal::FromSample<i16>,
{
    let channels = usize::from(layout.channels);
    let mut controller = PlayoutController::new(layout.rate, TARGET_LATENCY);
    let mut taken: Vec<i16> = Vec::new();
    let mut period: Vec<i16> = Vec::new();
    device.build_output_stream::<T, _, _>(
        config,
        move |data: &mut [T], _| {
            let frames = data.len() / channels;
            period.clear();
            period.resize(frames * channels, 0);
            let gain = {
                let mut shared = lock(&shared);
                let buffered = shared.queue.len() / channels;
                match controller.next_period(buffered, frames) {
                    Period::Silence => {}
                    Period::Play { skip, consume } => {
                        shared.queue.drain(..skip * channels);
                        taken.clear();
                        taken.extend(shared.queue.drain(..consume * channels));
                        stretch(&taken, channels, &mut period);
                    }
                    Period::Underrun { consume } => {
                        let samples = consume * channels;
                        for (slot, sample) in period.iter_mut().zip(shared.queue.drain(..samples)) {
                            *slot = sample;
                        }
                    }
                }
                shared.gain
            };
            for (frame_out, frame_in) in data.chunks_mut(channels).zip(period.chunks(channels)) {
                for (index, (out, sample)) in frame_out.iter_mut().zip(frame_in).enumerate() {
                    let scaled = f32::from(*sample) * gain[index.min(1)];
                    *out = T::from_sample(scaled as i16);
                }
            }
        },
        // Un fallo de la salida no debe tumbar nada: se calla y ya.
        |_| {},
        None,
    )
}

// ---------------------------------------------------------------------------
// Lo que IronRDP entrega
// ---------------------------------------------------------------------------

/// Extremo de un canal de sonido: decodifica y pasa las muestras a la
/// salida.
#[derive(Debug)]
pub(super) struct RemoteSound {
    sink: Arc<dyn Sink>,
    /// Por qué canal llega (para la traza).
    channel: &'static str,
    /// Decodificador del formato en uso.
    decoder: Option<(AudioFormat, AudioDecoder)>,
    decoded: Vec<i16>,
    converted: Vec<i16>,
    /// Bloques de audio recibidos (para la traza).
    blocks: u64,
}

impl RemoteSound {
    pub(super) fn new(sink: Arc<dyn Sink>, channel: &'static str) -> Self {
        Self {
            sink,
            channel,
            decoder: None,
            decoded: Vec::new(),
            converted: Vec::new(),
            blocks: 0,
        }
    }
}

/// ¿Es 1, 10, 100…? (Para anotar en la traza de vez en cuando.)
fn power_of_ten(n: u64) -> bool {
    let mut n = n;
    while n >= 10 && n.is_multiple_of(10) {
        n /= 10;
    }
    n == 1
}

/// Orden de preferencia de un formato (menor es mejor) para una salida.
fn preference(format: &AudioFormat, layout: Layout) -> (u8, u8, u32) {
    let pcm16 = format.format == WaveFormat::PCM && format.bits_per_sample == 16;
    let same_rate = format.n_samples_per_sec == layout.rate;
    let same_channels = format.n_channels == layout.channels.min(2);
    (
        // Primero lo que no pierde calidad, después los códecs.
        u8::from(!pcm16),
        u8::from(!same_rate) + u8::from(!same_channels),
        // A igualdad, la frecuencia más alta.
        u32::MAX - format.n_samples_per_sec,
    )
}

/// ¿Es un formato que se puede decodificar y con medidas razonables?
fn usable(format: &AudioFormat) -> bool {
    (1..=MAX_CHANNELS).contains(&format.n_channels)
        && RATES.contains(&format.n_samples_per_sec)
        && AudioDecoder::supports(format)
}

/// Pasa muestras intercaladas de `from` a `to` (canales y frecuencia),
/// añadiéndolas a `out`.
fn convert(samples: &[i16], from: Layout, to: Layout, out: &mut Vec<i16>) {
    let (cin, cout) = (usize::from(from.channels), usize::from(to.channels));
    if cin == 0 || cout == 0 {
        return;
    }
    let frames = samples.len() / cin;
    // Primero los canales: de uno se reparte a todos; de varios, cada canal
    // de salida toma el suyo (o la media, si se pasa a uno solo).
    let mut remixed = Vec::with_capacity(frames * cout);
    for frame in samples.chunks_exact(cin) {
        if cout == 1 && cin > 1 {
            let sum: i32 = frame.iter().map(|s| i32::from(*s)).sum();
            remixed.push((sum / cin as i32) as i16);
        } else {
            for channel in 0..cout {
                remixed.push(frame[if cin == 1 { 0 } else { channel.min(cin - 1) }]);
            }
        }
    }
    // Después la frecuencia, por interpolación lineal.
    if from.rate == to.rate || frames == 0 {
        out.extend_from_slice(&remixed);
        return;
    }
    let target = (frames as u64 * u64::from(to.rate) / u64::from(from.rate.max(1))) as usize;
    let start = out.len();
    out.resize(start + target * cout, 0);
    stretch(&remixed, cout, &mut out[start..]);
}

impl RdpsndClientHandler for RemoteSound {
    fn get_flags(&self) -> AudioFormatFlags {
        AudioFormatFlags::VOLUME
    }

    fn get_formats(&self) -> &[AudioFormat] {
        // (Se elige entre los que ofrece el servidor: véase `choose_formats`.)
        &[]
    }

    fn choose_formats(&self, server_formats: &[AudioFormat]) -> Vec<AudioFormat> {
        let layout = self.sink.layout();
        let mut formats: Vec<AudioFormat> = server_formats
            .iter()
            .filter(|f| usable(f))
            .cloned()
            .collect();
        formats.sort_by_key(|format| preference(format, layout));
        if super::tracing() {
            eprintln!(
                "[rdp] sonido: el servidor ofrece {} formatos por el canal {}; se aceptan {} \
                 (preferido: {:?}); salida {}×{} Hz",
                server_formats.len(),
                self.channel,
                formats.len(),
                formats.first(),
                layout.channels,
                layout.rate
            );
        }
        formats
    }

    fn wave(&mut self, format: &AudioFormat, _ts: u32, data: Cow<'_, [u8]>) {
        self.blocks += 1;
        if super::tracing() && power_of_ten(self.blocks) {
            eprintln!(
                "[rdp] sonido: {} bloques de audio recibidos por el canal {} (el último, {} \
                 bytes en {:?}, {} canales a {} Hz)",
                self.blocks,
                self.channel,
                data.len(),
                format.format,
                format.n_channels,
                format.n_samples_per_sec
            );
        }
        if !usable(format) {
            return;
        }
        if self
            .decoder
            .as_ref()
            .is_none_or(|(current, _)| current != format)
        {
            match AudioDecoder::new(format) {
                Ok(decoder) => self.decoder = Some((format.clone(), decoder)),
                Err(_) => {
                    self.decoder = None;
                    return;
                }
            }
        }
        let Some((_, decoder)) = &mut self.decoder else {
            return;
        };
        self.decoded.clear();
        // (Lo decodificado antes de un error se aprovecha.)
        let _ = decoder.decode(&data, &mut self.decoded);
        let from = Layout {
            rate: format.n_samples_per_sec,
            channels: format.n_channels,
        };
        self.converted.clear();
        convert(&self.decoded, from, self.sink.layout(), &mut self.converted);
        self.sink.push(&self.converted);
    }

    fn playback_latency(&self) -> Duration {
        self.sink.queued()
    }

    fn set_volume(&mut self, volume: VolumePdu) {
        let gain = |value: u16| f32::from(value) / f32::from(u16::MAX);
        self.sink
            .set_gain(gain(volume.volume_left), gain(volume.volume_right));
    }

    fn set_pitch(&mut self, _pitch: PitchPdu) {}

    fn close(&mut self) {
        if super::tracing() {
            eprintln!(
                "[rdp] sonido: se cierra el sonido del canal {} ({} bloques recibidos)",
                self.channel, self.blocks
            );
        }
        self.sink.clear();
    }
}

// ---------------------------------------------------------------------------
// Canales de sonido
// ---------------------------------------------------------------------------

/// Añade a los canales dinámicos los de sonido (MS-RDPEA 3.1.3): Windows 8 y
/// posteriores los prefieren al estático RDPSND y, si el cliente tiene
/// canales dinámicos pero no estos, el sonido no llega. Los dos comparten la
/// negociación (se hace por AUDIO_PLAYBACK_DVC) y el sonido puede llegar por
/// cualquiera de ellos. El servidor puede cerrarlos y volverlos a abrir:
/// cada vez se crea su extremo de nuevo, sobre el mismo estado.
pub(super) fn dynamic_channels(drdynvc: DrdynvcClient, sink: Arc<dyn Sink>) -> DrdynvcClient {
    let state = RdpsndDvcState::new(Box::new(RemoteSound::new(
        sink,
        ironrdp_rdpsnd::client::DVC_CHANNEL_NAME,
    )));
    let lossy = state.clone();
    drdynvc
        .with_dynamic_channel_factory(ironrdp_rdpsnd::client::DVC_CHANNEL_NAME, move || {
            TracedDvc(state.channel())
        })
        .with_dynamic_channel_factory(ironrdp_rdpsnd::client::LOSSY_DVC_CHANNEL_NAME, move || {
            TracedDvc(lossy.lossy_channel())
        })
}

/// Un canal dinámico de sonido que anota en la traza cuándo lo abre y lo
/// cierra el servidor.
#[derive(Debug)]
struct TracedDvc(RdpsndDvc);

ironrdp_core::impl_as_any!(TracedDvc);

impl DvcProcessor for TracedDvc {
    fn channel_name(&self) -> &str {
        self.0.channel_name()
    }

    fn start(&mut self, channel_id: u32) -> PduResult<Vec<DvcMessage>> {
        if super::tracing() {
            eprintln!(
                "[rdp] sonido: el servidor abre el canal dinámico {} ({channel_id})",
                self.0.channel_name()
            );
        }
        self.0.start(channel_id)
    }

    fn process(&mut self, channel_id: u32, payload: &[u8]) -> PduResult<Vec<DvcMessage>> {
        self.0.process(channel_id, payload)
    }

    fn close(&mut self, channel_id: u32) {
        if super::tracing() {
            eprintln!(
                "[rdp] sonido: el servidor cierra el canal dinámico {} ({channel_id})",
                self.0.channel_name()
            );
        }
        self.0.close(channel_id);
    }
}

impl DvcClientProcessor for TracedDvc {}

/// Un canal estático que anota en la traza lo que llega del servidor (el
/// tipo de cada PDU, según `describe`) y cuántos mensajes se le contestan.
/// Es para RDPSND y RDPDR, cuya negociación no se ve de otro modo.
#[derive(Debug)]
pub(super) struct Traced<T> {
    inner: T,
    /// Nombre del PDU que empieza por estos bytes (`None`: no se anota).
    describe: fn(&[u8]) -> Option<String>,
}

impl<T> Traced<T> {
    pub(super) fn new(inner: T, describe: fn(&[u8]) -> Option<String>) -> Self {
        Self { inner, describe }
    }
}

impl<T: 'static> ironrdp_core::AsAny for Traced<T> {
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl<T: SvcProcessor + 'static> SvcProcessor for Traced<T> {
    fn channel_name(&self) -> ChannelName {
        self.inner.channel_name()
    }

    fn compression_condition(&self) -> CompressionCondition {
        self.inner.compression_condition()
    }

    fn channel_options(&self) -> ChannelOptions {
        self.inner.channel_options()
    }

    fn start(&mut self) -> PduResult<Vec<SvcMessage>> {
        self.inner.start()
    }

    fn process(&mut self, payload: &[u8]) -> PduResult<Vec<SvcMessage>> {
        let result = self.inner.process(payload);
        if super::tracing()
            && let Some(what) = (self.describe)(payload)
        {
            let name = self.inner.channel_name();
            eprintln!(
                "[rdp] canal {}: llega {what} ({} bytes); {}",
                String::from_utf8_lossy(name.as_bytes()).trim_end_matches('\0'),
                payload.len(),
                match &result {
                    Ok(replies) => format!("se contestan {} mensajes", replies.len()),
                    Err(error) => format!("error al atenderlo: {error}"),
                }
            );
        }
        result
    }
}

impl<T: SvcClientProcessor + 'static> SvcClientProcessor for Traced<T> {}

/// El tipo de un PDU de RDPSND (MS-RDPEA 2.2.1), salvo los de audio (que se
/// cuentan en [`RemoteSound`]).
pub(super) fn describe_rdpsnd(payload: &[u8]) -> Option<String> {
    let name = match payload.first()? {
        0x01 => "SNDC_CLOSE",
        // Audio. (Los datos de un Wave antiguo empiezan por cuatro ceros.)
        0x00 | 0x02 | 0x0A | 0x0B | 0x0D => return None,
        0x03 => "SNDC_SETVOLUME",
        0x04 => "SNDC_SETPITCH",
        0x06 => "SNDC_TRAINING",
        0x07 => "SNDC_FORMATS",
        0x08 => "SNDC_CRYPTKEY",
        0x09 => "SNDC_WAVEENCRYPT",
        0x0C => "SNDC_QUALITYMODE",
        other => return Some(format!("un PDU de tipo 0x{other:02X}")),
    };
    Some(name.to_string())
}

/// El tipo de un PDU de RDPDR (MS-RDPEFS 2.2.1.1).
pub(super) fn describe_rdpdr(payload: &[u8]) -> Option<String> {
    let [c0, c1, p0, p1, ..] = *payload else {
        return Some("un PDU corto".to_string());
    };
    let component = u16::from_le_bytes([c0, c1]);
    let packet = u16::from_le_bytes([p0, p1]);
    let name = match (component, packet) {
        (0x4472, 0x496E) => "SERVER_ANNOUNCE",
        (0x4472, 0x4343) => "CLIENTID_CONFIRM",
        (0x4472, 0x5350) => "SERVER_CAPABILITY",
        (0x4472, 0x6472) => "DEVICE_REPLY",
        (0x4472, 0x4952) => "DEVICE_IOREQUEST",
        (0x4472, 0x554C) => "USER_LOGGEDON",
        (0x5052, _) => "un PDU de impresoras",
        _ => {
            return Some(format!(
                "un PDU de componente 0x{component:04X} y tipo 0x{packet:04X}"
            ));
        }
    };
    Some(name.to_string())
}

#[cfg(test)]
mod tests {
    use ironrdp_rdpsnd::client::Rdpsnd;
    use ironrdp_rdpsnd::server::{
        NegotiatedFormat, RdpsndError, RdpsndServer, RdpsndServerHandler,
    };
    use ironrdp_svc::{SvcMessage, SvcProcessor};

    use super::*;

    /// Una salida de pega que se queda con todo.
    #[derive(Debug)]
    struct Capture {
        layout: Layout,
        samples: Mutex<Vec<i16>>,
        gain: Mutex<[f32; 2]>,
    }

    impl Capture {
        fn new(rate: u32, channels: u16) -> Arc<Self> {
            Arc::new(Self {
                layout: Layout { rate, channels },
                samples: Mutex::new(Vec::new()),
                gain: Mutex::new([1.0, 1.0]),
            })
        }
    }

    impl Sink for Capture {
        fn layout(&self) -> Layout {
            self.layout
        }

        fn push(&self, samples: &[i16]) {
            self.samples.lock().unwrap().extend_from_slice(samples);
        }

        fn set_gain(&self, left: f32, right: f32) {
            *self.gain.lock().unwrap() = [left, right];
        }
    }

    fn pcm(rate: u32, channels: u16) -> AudioFormat {
        AudioFormat {
            format: WaveFormat::PCM,
            n_channels: channels,
            n_samples_per_sec: rate,
            n_avg_bytes_per_sec: rate * u32::from(channels) * 2,
            n_block_align: channels * 2,
            bits_per_sample: 16,
            data: None,
        }
    }

    fn alaw(rate: u32, channels: u16) -> AudioFormat {
        AudioFormat {
            format: WaveFormat::ALAW,
            n_channels: channels,
            n_samples_per_sec: rate,
            n_avg_bytes_per_sec: rate * u32::from(channels),
            n_block_align: channels,
            bits_per_sample: 8,
            data: None,
        }
    }

    #[test]
    fn formats_are_chosen_for_the_output() {
        let sound = RemoteSound::new(Capture::new(48_000, 2), "prueba");
        let mut weird = pcm(48_000, 2);
        weird.n_channels = 40;
        let aac = AudioFormat {
            format: WaveFormat::AAC_MS,
            ..pcm(48_000, 2)
        };
        let offered = [
            alaw(22_050, 1),
            pcm(22_050, 2),
            aac,
            pcm(44_100, 2),
            weird,
            pcm(48_000, 2),
            pcm(1_000_000, 2),
        ];
        let chosen = sound.choose_formats(&offered);
        // Lo que no se sabe decodificar o no es razonable, fuera; primero el
        // PCM con la disposición de la salida, el códec al final.
        assert_eq!(
            chosen,
            [
                pcm(48_000, 2),
                pcm(44_100, 2),
                pcm(22_050, 2),
                alaw(22_050, 1)
            ]
        );
    }

    #[test]
    fn channels_and_rates_are_converted() {
        let mono = Layout {
            rate: 8_000,
            channels: 1,
        };
        let stereo = Layout {
            rate: 8_000,
            channels: 2,
        };
        let mut out = Vec::new();
        convert(&[1, 2, 3], mono, stereo, &mut out);
        assert_eq!(out, [1, 1, 2, 2, 3, 3]);
        out.clear();
        convert(&[10, 20, -4, 4], stereo, mono, &mut out);
        assert_eq!(out, [15, 0]);
        out.clear();
        // Doble frecuencia: doble de muestras, con los extremos en su sitio.
        let fast = Layout {
            rate: 16_000,
            channels: 2,
        };
        let input: Vec<i16> = (0..100).flat_map(|i| [i * 10, -i * 10]).collect();
        convert(&input, stereo, fast, &mut out);
        assert_eq!(out.len(), input.len() * 2);
        assert_eq!(&out[..2], &[0, 0]);
        let last = &out[out.len() - 2..];
        assert!(
            (last[0] - 990).abs() <= 10 && (last[1] + 990).abs() <= 10,
            "{last:?}"
        );
    }

    /// El servidor de pega: ofrece un formato y lo usa.
    #[derive(Debug)]
    struct Server {
        formats: Vec<AudioFormat>,
    }

    impl RdpsndServerHandler for Server {
        fn get_formats(&self) -> &[AudioFormat] {
            &self.formats
        }

        fn choose_format<'a>(
            &mut self,
            common: &'a [NegotiatedFormat],
        ) -> Option<&'a NegotiatedFormat> {
            common.first()
        }

        fn start(&mut self, _: &NegotiatedFormat) -> Result<(), Box<dyn RdpsndError>> {
            Ok(())
        }

        fn stop(&mut self) {}
    }

    /// Canal RDPSND en memoria: el extremo servidor de IronRDP frente al
    /// nuestro.
    struct Wire {
        server: RdpsndServer,
        client: Rdpsnd,
    }

    impl Wire {
        fn new(offered: Vec<AudioFormat>, sink: Arc<dyn Sink>) -> Self {
            let mut wire = Self {
                server: RdpsndServer::new(Box::new(Server { formats: offered })),
                client: Rdpsnd::new(Box::new(RemoteSound::new(sink, "prueba"))),
            };
            let hello = wire.server.start().unwrap();
            wire.deliver(hello);
            // Formatos del cliente → entrenamiento → confirmación.
            let training = wire.server.training_pdu().unwrap();
            wire.deliver(training.into());
            assert!(wire.server.is_ready(), "negociación terminada");
            wire
        }

        fn deliver(&mut self, messages: Vec<SvcMessage>) {
            for message in messages {
                let payload = message.encode_unframed_pdu().unwrap();
                let replies = self.client.process(&payload).unwrap();
                for reply in replies {
                    let payload = reply.encode_unframed_pdu().unwrap();
                    let back = self.server.process(&payload).unwrap();
                    self.deliver(back);
                }
            }
        }
    }

    /// Un seno de `hz` a `rate`, en estéreo, como PCM de 16 bits.
    fn sine(hz: f64, rate: u32, frames: usize) -> Vec<i16> {
        (0..frames)
            .flat_map(|i| {
                let v = (i as f64 * hz * std::f64::consts::TAU / f64::from(rate)).sin();
                let s = (v * 12_000.0) as i16;
                [s, s]
            })
            .collect()
    }

    /// Cruces por cero del canal izquierdo.
    fn crossings(samples: &[i16]) -> usize {
        let left: Vec<i16> = samples.iter().step_by(2).copied().collect();
        left.windows(2).filter(|w| (w[0] < 0) != (w[1] < 0)).count()
    }

    #[test]
    fn remote_sound_arrives_decoded_and_is_saved_as_wav() {
        let dir = tempfile::tempdir().unwrap();
        // El servidor manda PCM a 44,1 kHz; la salida va a 48 kHz.
        let sink = Capture::new(48_000, 2);
        let mut wire = Wire::new(vec![pcm(44_100, 2)], sink.clone());
        // Un segundo de un seno de 441 Hz, en bloques de 100 ms.
        let tone = sine(441.0, 44_100, 44_100);
        for (n, block) in tone.chunks(4_410 * 2).enumerate() {
            let data: Vec<u8> = block.iter().flat_map(|s| s.to_le_bytes()).collect();
            let wave = wire.server.wave(data, n as u32 * 100).unwrap();
            wire.deliver(wave.into());
        }
        let samples = sink.samples.lock().unwrap().clone();
        // Un segundo a 48 kHz, en estéreo (±1 muestra por bloque).
        assert!(
            (samples.len() as i64 - 96_000).abs() <= 40,
            "{}",
            samples.len()
        );
        // La misma nota: 441 Hz son 882 cruces por cero en un segundo.
        let n = crossings(&samples);
        assert!((870..=894).contains(&n), "{n} cruces");
        let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap();
        assert!((11_000..=12_000).contains(&peak), "pico {peak}");
        // Lo mismo, guardado como WAV (lo que hace GODREMOTE_RDP_SONIDO_WAV).
        let path = dir.path().join("remoto.wav");
        let wav = WavFile::create(&path).unwrap();
        wav.push(&samples);
        drop(wav);
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(
            bytes[..44],
            wav_header(WavFile::LAYOUT, samples.len() as u32 * 2)
        );
        assert_eq!(bytes.len(), 44 + samples.len() * 2);
        let back: Vec<i16> = bytes[44..]
            .chunks(2)
            .map(|b| i16::from_le_bytes([b[0], b[1]]))
            .collect();
        assert_eq!(back, samples);

        // El volumen que pide el servidor llega a la salida.
        let volume = wire.server.set_volume(0x8000, 0xFFFF).unwrap();
        wire.deliver(volume.into());
        let gain = *sink.gain.lock().unwrap();
        assert!((gain[0] - 0.5).abs() < 0.01 && gain[1] == 1.0, "{gain:?}");
    }

    #[test]
    fn compressed_and_mono_sound_is_decoded_too() {
        // G.711 (A-law) en mono a 22,05 kHz hacia una salida estéreo a 44,1.
        let sink = Capture::new(44_100, 2);
        let mut wire = Wire::new(vec![alaw(22_050, 1)], sink.clone());
        let tone: Vec<i16> = sine(441.0, 22_050, 22_050).into_iter().step_by(2).collect();
        let data: Vec<u8> = tone
            .iter()
            .map(|s| ironrdp_rdpsnd::codec::linear_to_alaw(*s))
            .collect();
        let wave = wire.server.wave(data, 0).unwrap();
        wire.deliver(wave.into());
        let samples = sink.samples.lock().unwrap().clone();
        assert!(
            (samples.len() as i64 - 88_200).abs() <= 4,
            "{}",
            samples.len()
        );
        // Los dos canales iguales (venía en mono) y la misma nota.
        assert!(samples.chunks(2).all(|f| f[0] == f[1]));
        let n = crossings(&samples);
        assert!((870..=894).contains(&n), "{n} cruces");
    }

    /// Bytes ya codificados, para pasarlos por un canal dinámico.
    struct Raw(Vec<u8>);

    impl ironrdp_core::Encode for Raw {
        fn encode(
            &self,
            dst: &mut ironrdp_core::WriteCursor<'_>,
        ) -> ironrdp_core::EncodeResult<()> {
            ironrdp_core::ensure_size!(in: dst, size: self.0.len());
            dst.write_slice(&self.0);
            Ok(())
        }

        fn name(&self) -> &'static str {
            "Raw"
        }

        fn size(&self) -> usize {
            self.0.len()
        }
    }

    impl ironrdp_dvc::DvcEncode for Raw {}

    fn raw(messages: Vec<SvcMessage>) -> Vec<DvcMessage> {
        messages
            .into_iter()
            .map(|message| Box::new(Raw(message.encode_unframed_pdu().unwrap())) as DvcMessage)
            .collect()
    }

    /// El extremo servidor de AUDIO_PLAYBACK_DVC: el RDPSND de IronRDP
    /// (los mismos PDUs) sobre un canal dinámico.
    #[derive(Debug)]
    struct ServerDvc(Arc<Mutex<RdpsndServer>>);

    ironrdp_core::impl_as_any!(ServerDvc);

    impl DvcProcessor for ServerDvc {
        fn channel_name(&self) -> &str {
            ironrdp_rdpsnd::client::DVC_CHANNEL_NAME
        }

        fn start(&mut self, _: u32) -> PduResult<Vec<DvcMessage>> {
            Ok(raw(self.0.lock().unwrap().start()?))
        }

        fn process(&mut self, _: u32, payload: &[u8]) -> PduResult<Vec<DvcMessage>> {
            Ok(raw(self.0.lock().unwrap().process(payload)?))
        }
    }

    impl ironrdp_dvc::DvcServerProcessor for ServerDvc {}

    /// Los canales dinámicos en memoria: los del cliente (con los de
    /// sonido) frente a un servidor que abre AUDIO_PLAYBACK_DVC.
    struct DvcWire {
        client: DrdynvcClient,
        server: ironrdp_dvc::DrdynvcServer,
    }

    impl DvcWire {
        fn deliver_to_client(&mut self, messages: Vec<SvcMessage>) {
            for message in messages {
                let payload = message.encode_unframed_pdu().unwrap();
                let replies = self.client.process(&payload).unwrap();
                self.deliver_to_server(replies);
            }
        }

        fn deliver_to_server(&mut self, messages: Vec<SvcMessage>) {
            for message in messages {
                let payload = message.encode_unframed_pdu().unwrap();
                let replies = self.server.process(&payload).unwrap();
                self.deliver_to_client(replies);
            }
        }
    }

    #[test]
    fn sound_also_arrives_by_the_dynamic_channel() {
        // Windows 8 y posteriores mandan el sonido por AUDIO_PLAYBACK_DVC
        // si el cliente tiene canales dinámicos: se negocia y se oye igual.
        let sink = Capture::new(48_000, 2);
        let rdpsnd = Arc::new(Mutex::new(RdpsndServer::new(Box::new(Server {
            formats: vec![pcm(48_000, 2)],
        }))));
        let mut wire = DvcWire {
            client: dynamic_channels(DrdynvcClient::new(), sink.clone()),
            server: ironrdp_dvc::DrdynvcServer::new()
                .with_dynamic_channel(ServerDvc(rdpsnd.clone())),
        };
        let hello = wire.server.start().unwrap();
        wire.deliver_to_client(hello);
        let channel = wire
            .server
            .get_channel_id_by_type::<ServerDvc>()
            .expect("el cliente acepta el canal de sonido");
        let send = |wire: &mut DvcWire, messages: Vec<SvcMessage>| {
            let messages = ironrdp_dvc::encode_dvc_messages(
                channel,
                raw(messages),
                ironrdp_svc::ChannelFlags::empty(),
            )
            .unwrap();
            wire.deliver_to_client(messages);
        };
        let training = rdpsnd.lock().unwrap().training_pdu().unwrap();
        send(&mut wire, training.into());
        assert!(rdpsnd.lock().unwrap().is_ready(), "negociación terminada");
        // Medio segundo de un seno de 440 Hz, en bloques de 100 ms.
        let tone = sine(440.0, 48_000, 24_000);
        for (n, block) in tone.chunks(4_800 * 2).enumerate() {
            let data: Vec<u8> = block.iter().flat_map(|s| s.to_le_bytes()).collect();
            let wave = rdpsnd.lock().unwrap().wave(data, n as u32 * 100).unwrap();
            send(&mut wire, wave.into());
        }
        let samples = sink.samples.lock().unwrap().clone();
        assert_eq!(samples, tone);
    }

    #[test]
    fn opening_the_output_never_hangs_or_panics() {
        // Aquí (y en el CI) no suele haber salida de audio: debe fallar con
        // un mensaje, a tiempo. Si la hay, se abre y se cierra.
        let started = std::time::Instant::now();
        match Output::open() {
            Ok(output) => {
                output.push(&[0; 64]);
                drop(output);
            }
            Err(error) => assert!(!error.is_empty()),
        }
        assert!(started.elapsed() < OPEN_TIMEOUT + Duration::from_secs(2));
    }
}
