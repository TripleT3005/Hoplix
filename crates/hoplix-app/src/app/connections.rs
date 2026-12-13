use std::sync::Arc;

use hoplix_core::{ConnectionOptions, Error, ErrorKind, FileSystem, HostKeyTrust, TrustStore};
use iced::Task;

use super::{Dialog, Hoplix, Message, Page, host_key_dialog, pending_trust};

impl Hoplix {
    // Connections

    pub(crate) fn connect(&mut self, trust: Option<HostKeyTrust>) -> Task<Message> {
        if self.connect_form.connecting {
            return Task::none();
        }
        let route = self.connect_form.to_route();
        let params = match self
            .connect_form
            .to_params()
            .and_then(|params| route.clone().map(|route| (params, route)))
        {
            Ok(params) => params,
            Err(invalid) => {
                if invalid.is_route() {
                    self.connect_form.advanced_open = true;
                }
                self.connect_form.invalid = Some(invalid);
                return Task::none();
            }
        };
        let (params, route) = params;
        let Some(trust_store) = self.config_dir.as_deref().map(TrustStore::in_directory) else {
            self.connect_form.error = Some(Error::new(ErrorKind::Other, "known_hosts"));
            return Task::none();
        };
        let options = self
            .connect_form
            .site
            .as_ref()
            .and_then(|id| self.sites.get(id))
            .map(|site| site.options.clone())
            .unwrap_or_default();
        let options = ConnectionOptions {
            base_path: self.connect_form.effective_base_path(),
            ..options
        };
        match trust {
            Some(trust) => self.trusted.push(trust),
            None => self.trusted.clear(),
        }
        self.connect_form.connecting = true;
        self.connect_form.error = None;
        Task::perform(
            (self.services.connector)(params, route, options, trust_store, self.trusted.clone()),
            Message::Connected,
        )
    }

    pub(super) fn finish_connect(
        &mut self,
        result: Result<Arc<dyn FileSystem>, Error>,
    ) -> Task<Message> {
        self.connect_form.connecting = false;
        let error = match result {
            Ok(file_system) => {
                self.trusted.clear();
                if self.notice.as_deref() == Some(self.strings.get("transfer.not_connected")) {
                    self.notice = None;
                }
                return self.open_connection(file_system);
            }
            Err(error) => error,
        };
        if let Some(pending) = pending_trust(&error, &self.trusted, &self.connect_form) {
            let question = host_key_dialog(&error, pending, &self.connect_form, None);
            if self.dialog.is_some() {
                self.waiting_dialogs.push_back(question);
            } else {
                self.dialog = Some(question);
            }
            return Task::none();
        }
        self.trusted.clear();
        self.connect_form.error = Some(error);
        self.page = Page::Connect;
        Task::none()
    }

    pub(super) fn answer_host_key(&mut self, answer: Option<bool>) -> Task<Message> {
        let Some(Dialog::HostKey {
            fingerprint,
            address,
            upload,
            ..
        }) = self.dialog.take()
        else {
            return Task::none();
        };
        let trust = answer.map(|remember| HostKeyTrust {
            address,
            fingerprint,
            remember,
        });
        if let Some(upload) = upload {
            return self.resume_copy(upload, trust);
        }
        match trust {
            Some(trust) => self.connect(Some(trust)),
            None => {
                self.trusted.clear();
                Task::none()
            }
        }
    }
}
