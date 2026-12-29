use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui;

/// Travail exécuté hors du fil de l'interface, pour ne jamais la bloquer.
pub struct Task<T>(Receiver<T>);

pub enum Poll<T> {
    Pending,
    Done(T),
    /// Le travail s'est interrompu (panique) sans donner de résultat.
    Crashed,
}

impl<T: Send + 'static> Task<T> {
    pub fn spawn(ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) -> Self {
        let (sender, receiver) = channel();
        let repaint = RepaintOnDrop(ctx.clone());
        std::thread::spawn(move || {
            // Déclaré en premier, donc libéré en dernier : l'interface est
            // réveillée après l'envoi, ou après la fermeture du canal.
            let _repaint = repaint;
            let sender = sender;
            let _ = sender.send(work());
        });
        Self(receiver)
    }

    pub fn poll(&self) -> Poll<T> {
        match self.0.try_recv() {
            Ok(value) => Poll::Done(value),
            Err(TryRecvError::Empty) => Poll::Pending,
            Err(TryRecvError::Disconnected) => Poll::Crashed,
        }
    }
}

struct RepaintOnDrop(egui::Context);

impl Drop for RepaintOnDrop {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}
