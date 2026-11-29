//! A JSON post (`localixd link`'s `POST <service>/daemon/pair`): the address held
//! to the same rule as every fetch, no redirect followed, the answer's body cut at its cap.

use crate::HttpError;
use crate::address::Address;
use crate::fetch::{Client, read_body};

impl Client {
    /// `body` posted to `url` as JSON (`localixd link`'s `POST <service>/daemon/pair`): its
    /// status, whatever it is, and its body, at most `limit` bytes. No redirect is followed (a
    /// 3xx is answered as its status), so a code sent never travels on to another address.
    ///
    /// # Errors
    /// [`HttpError`]: an address that may not be fetched, a body over the cap, a failed
    /// connection or TLS, or the deadline.
    pub async fn post_json(
        &self,
        url: &str,
        body: &[u8],
        limit: u64,
    ) -> Result<(u16, Vec<u8>), HttpError> {
        let agent = self.agent().clone();
        let (url, body) = (url.to_owned(), body.to_vec());
        tokio::task::spawn_blocking(move || {
            let address = Address::parse(&url)?;
            let response = agent
                .post(address.uri().clone())
                .header("content-type", "application/json")
                .header("accept", "application/json")
                .send(&body[..])
                .map_err(|source| HttpError::Transport {
                    url: url.clone(),
                    source: Box::new(source),
                })?;
            let status = response.status().as_u16();
            let mut bytes = Vec::new();
            read_body(response, &address, limit, |chunk| {
                bytes.extend_from_slice(chunk);
                Ok(())
            })
            .map_err(|failure| failure.into_error(&url))?;
            Ok((status, bytes))
        })
        .await?
    }
}
