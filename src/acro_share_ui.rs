use acro_share::{
    Config, Nearby, NearbyListener, NetStatus, Offer, Peer, SpeedResult, TransferResult,
    Visibility,
};
use eframe::egui;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;

#[derive(Debug, Clone)]
pub enum ShareEvent {
    PeersChanged(Vec<Peer>),
    Offer(Offer),
    Receiving(Offer),
    Progress { transfer: u64, done: u64, total: u64 },
    Finished { transfer: u64, result: TransferResult },
    PairingCode { peer: String, code: String },
    Paired { peer: String, ok: bool },
    VisibilityChanged(Visibility),
    Status(NetStatus),
}

struct ChannelListener {
    tx: Sender<ShareEvent>,
}

impl NearbyListener for ChannelListener {
    fn peers_changed(&self, peers: Vec<Peer>) {
        let _ = self.tx.send(ShareEvent::PeersChanged(peers));
    }
    fn offer(&self, offer: Offer) {
        let _ = self.tx.send(ShareEvent::Offer(offer));
    }
    fn receiving(&self, offer: Offer) {
        let _ = self.tx.send(ShareEvent::Receiving(offer));
    }
    fn progress(&self, transfer: u64, done: u64, total: u64) {
        let _ = self.tx.send(ShareEvent::Progress { transfer, done, total });
    }
    fn finished(&self, transfer: u64, result: TransferResult) {
        let _ = self.tx.send(ShareEvent::Finished { transfer, result });
    }
    fn pairing_code(&self, peer: String, code: String) {
        let _ = self.tx.send(ShareEvent::PairingCode { peer, code });
    }
    fn paired(&self, peer: String, ok: bool) {
        let _ = self.tx.send(ShareEvent::Paired { peer, ok });
    }
    fn visibility_changed(&self, visibility: Visibility) {
        let _ = self.tx.send(ShareEvent::VisibilityChanged(visibility));
    }
    fn speed_measured(&self, _peer: String, _result: SpeedResult) {}
    fn status(&self, status: NetStatus) {
        let _ = self.tx.send(ShareEvent::Status(status));
    }
}

pub struct AcroShareState {
    pub nearby: Option<Arc<Nearby>>,
    nearby_rx: Option<mpsc::Receiver<Result<Arc<Nearby>, String>>>,
    pub rx: Receiver<ShareEvent>,
    pub inbox_dir: PathBuf,
    pub peers: Vec<Peer>,
    pub pending_offers: Vec<Offer>,
    pub active_pairing: Option<(String, String)>, // (peer_id, 6-digit code)
    pub status_log: String,
    pub visibility: Visibility,
    pub active_transfer: Option<u64>,
    pub progress: Option<(u64, u64)>, // (done, total)
}

impl AcroShareState {
    pub fn start(state_dir: PathBuf, inbox_dir: PathBuf, device_name: String) -> Self {
        let (tx, rx) = mpsc::channel();
        let listener = Arc::new(ChannelListener { tx });

        let cfg = Config {
            name: device_name,
            os: std::env::consts::OS.to_string(),
            state_dir: state_dir.to_string_lossy().to_string(),
            inbox: inbox_dir.to_string_lossy().to_string(),
            auto_accept_trusted: false,
            port: 0,
            discovery: true,
            everyone_minutes: 10,
            local_only: false,
        };

        let (ntx, nrx) = mpsc::channel();
        let (nearby, status_log) = (None, "AcroShare starting in background...".to_string());
        std::thread::spawn(move || {
            let res = Nearby::start(cfg, listener).map_err(|e| e.to_string());
            let _ = ntx.send(res);
        });

        Self {
            nearby,
            nearby_rx: Some(nrx),
            rx,
            inbox_dir,
            peers: Vec::new(),
            pending_offers: Vec::new(),
            active_pairing: None,
            status_log,
            visibility: Visibility::Trusted,
            active_transfer: None,
            progress: None,
        }
    }

    /// Call once per egui update() frame to drain background events without blocking.
    pub fn poll_events(&mut self) {
        if let Some(rx) = &self.nearby_rx {
            if let Ok(res) = rx.try_recv() {
                match res {
                    Ok(n) => {
                        self.nearby = Some(n);
                        self.status_log = "AcroShare listening (mDNS + QUIC/TLS 1.3)".to_string();
                    }
                    Err(e) => {
                        self.status_log = format!("AcroShare failed to start: {}", e);
                    }
                }
                self.nearby_rx = None;
            }
        }
        while let Ok(ev) = self.rx.try_recv() {
            match ev {
                ShareEvent::PeersChanged(p) => self.peers = p,
                ShareEvent::Offer(o) => self.pending_offers.push(o),
                ShareEvent::Receiving(o) => {
                    self.active_transfer = Some(o.transfer);
                    self.status_log = format!("Receiving from {}...", o.from_name);
                }
                ShareEvent::Progress { transfer, done, total } => {
                    self.active_transfer = Some(transfer);
                    self.progress = Some((done, total));
                }
                ShareEvent::Finished { transfer, result } => {
                    if self.active_transfer == Some(transfer) {
                        self.active_transfer = None;
                    }
                    self.progress = None;
                    self.status_log = format!("Transfer #{} finished: {:?}", transfer, result);
                }
                ShareEvent::PairingCode { peer, code } => {
                    self.active_pairing = Some((peer, code));
                }
                ShareEvent::Paired { peer, ok } => {
                    self.active_pairing = None;
                    self.status_log = if ok {
                        format!("Paired with {}", peer)
                    } else {
                        format!("Pairing declined/failed with {}", peer)
                    };
                }
                ShareEvent::VisibilityChanged(v) => self.visibility = v,
                ShareEvent::Status(s) => self.status_log = format!("{:?}", s),
            }
        }
    }

    /// Renders the AcroShare (LAN) UI panel.
    pub fn render_panel(&mut self, ui: &mut egui::Ui, active_pdf: Option<&Path>) {
        ui.horizontal(|ui| {
            ui.heading("AcroShare (LAN)");
            if ui.button("Refresh").clicked() {
                if let Some(n) = &self.nearby {
                    n.refresh();
                }
            }
        });
        ui.label(&self.status_log);

        // Visibility selector
        ui.horizontal(|ui| {
            ui.label("Visibility:");
            let mut changed = false;
            if ui.selectable_label(self.visibility == Visibility::Off, "Off").clicked() {
                self.visibility = Visibility::Off;
                changed = true;
            }
            if ui.selectable_label(self.visibility == Visibility::Trusted, "Paired Only").clicked() {
                self.visibility = Visibility::Trusted;
                changed = true;
            }
            if ui.selectable_label(self.visibility == Visibility::Everyone, "Everyone (10m)").clicked() {
                self.visibility = Visibility::Everyone;
                changed = true;
            }
            if changed {
                if let Some(n) = &self.nearby {
                    n.set_visibility(self.visibility);
                }
            }
        });

        // Active transfer progress bar + Cancel button
        if let Some((done, total)) = self.progress {
            let frac = if total > 0 { done as f32 / total as f32 } else { 0.0 };
            ui.horizontal(|ui| {
                ui.add(egui::ProgressBar::new(frac).show_percentage());
                if let (Some(n), Some(tid)) = (&self.nearby, self.active_transfer) {
                    if ui.button("Cancel").clicked() {
                        n.cancel(tid);
                    }
                }
            });
        }

        // 6-digit pairing confirmation
        if let Some((peer_id, code)) = self.active_pairing.clone() {
            ui.group(|ui| {
                ui.label(format!("Pairing code: {}", code));
                ui.horizontal(|ui| {
                    if ui.button("Accept").clicked() {
                        if let Some(n) = &self.nearby {
                            n.confirm_pairing(peer_id.clone(), true);
                        }
                    }
                    if ui.button("Decline").clicked() {
                        if let Some(n) = &self.nearby {
                            n.confirm_pairing(peer_id.clone(), false);
                        }
                    }
                });
            });
        }

        // Incoming file offers
        if !self.pending_offers.is_empty() {
            ui.separator();
            ui.label("Incoming offers:");
            let offers = self.pending_offers.clone();
            let dest = self.inbox_dir.to_string_lossy().to_string();
            for offer in offers {
                ui.group(|ui| {
                    ui.label(format!("From: {}", offer.from_name));
                    ui.horizontal(|ui| {
                        if ui.button("Accept").clicked() {
                            if let Some(n) = &self.nearby {
                                n.accept(offer.id, dest.clone());
                            }
                            self.pending_offers.retain(|o| o.id != offer.id);
                        }
                        if ui.button("Reject").clicked() {
                            if let Some(n) = &self.nearby {
                                n.reject(offer.id);
                            }
                            self.pending_offers.retain(|o| o.id != offer.id);
                        }
                    });
                });
            }
        }

        // Nearby peers list with Pair and Send PDF buttons
        ui.separator();
        ui.label(format!("Nearby devices ({}):", self.peers.len()));
        if self.peers.is_empty() {
            ui.weak("No devices discovered on LAN yet...");
        } else {
            let peers = self.peers.clone();
            for peer in peers {
                ui.horizontal(|ui| {
                    ui.label(format!("{} ({})", peer.name, peer.os));
                    if ui.button("Pair").clicked() {
                        if let Some(n) = &self.nearby {
                            match n.pair(peer.id.clone()) {
                                Ok(()) => self.status_log = format!("Pairing with {}...", peer.name),
                                Err(e) => self.status_log = format!("Pair error: {}", e),
                            }
                        }
                    }
                    let can_send = active_pdf.is_some() && self.nearby.is_some();
                    if ui.add_enabled(can_send, egui::Button::new("Send PDF")).clicked() {
                        if let (Some(n), Some(pdf)) = (&self.nearby, active_pdf) {
                            match n.send(peer.id.clone(), vec![pdf.to_string_lossy().to_string()]) {
                                Ok(tid) => {
                                    self.active_transfer = Some(tid);
                                    self.status_log = format!("Sending {} to {}...", pdf.display(), peer.name);
                                }
                                Err(e) => self.status_log = format!("Send error: {}", e),
                            }
                        }
                    }
                });
            }
        }
    }
}
