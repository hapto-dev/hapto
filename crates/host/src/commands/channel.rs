//! [`Channel`], through which a command streams messages to the page that
//! called it, as Tauri's `ipc::Channel` does, and [`ChannelArg`], the
//! channel as the page's arguments name it.

use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::de::{self, Deserializer, Visitor};
use serde::{Deserialize, Serialize};

use crate::mailbox::{Mailbox, Returned};

/// A stream of messages from a command to the page that called it, as
/// Tauri's `ipc::Channel` is. The page makes one, `new Channel<T>()` from
/// `@hapto/page`, with an `onmessage` handler, and passes it as an argument,
/// and the command takes it as a parameter of type `Channel<T>`.
///
/// Each [`send`](Self::send) reaches the page in the order sent, and before
/// the call's own result when the command sent it first, so a load's
/// progress arrives before the load resolves. Any thread but the audio
/// thread may send, and a clone sends through the same channel, so a command
/// may keep one after it returns. The channel ends, and the page frees its
/// end, once every clone is dropped.
///
/// The page may go while the command runs, because the editor closed or the
/// page reloaded. A send then succeeds and the message is dropped, as Tauri
/// drops one for a closed window, so `?` on a send never stops work that the
/// plugin keeps. [`is_closed`](Self::is_closed) says that the page is gone,
/// for a stream that lives past the call, such as a log, which a plugin
/// writes as a plain command that keeps its channel and sends from
/// [`Plugin::idle`](crate::Plugin::idle). A send fails only once the
/// instance has ended, or for a message that doesn't encode. A level meter
/// needs no channel, because its processor writes a
/// [`LiveValue`](hapto_params::LiveValue).
///
/// # Examples
///
/// An async command that reports how far it has come:
///
/// ```
#[doc = include_str!("../../doc/commands.rs")]
/// use hapto_host::ipc::Channel;
/// use hapto_host::{Commands, Driver, Plugin};
///
/// struct Sampler;
///
/// #[hapto_host::commands]
/// impl Sampler {
///     /// Loads every sample in the library, and reports each one.
///     async fn load_all(progress: Channel<u32>) -> Result<u32, String> {
///         for done in 1..=3 {
///             progress.send(done)?;
///         }
///         Ok(3)
///     }
/// }
///
/// impl Plugin for Sampler {
///     const COMMANDS: Commands<Self> = Commands::methods();
///     // ...
/// #   rest_of_plugin!(Sampler);
/// }
///
/// let (params, parts) = Parts::for_plugin::<Sampler>()?;
/// let driver = Driver::of(&parts);
/// let mut sampler = Sampler::new(params, parts);
/// let args = serde_json::json!({ "progress": "__CHANNEL__:1" });
/// assert_eq!(driver.call(&mut sampler, "load_all", args), Ok(3.into()));
/// assert_eq!(driver.messages(1), [1, 2, 3]);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub struct Channel<T> {
    opened: Arc<Opened>,
    message: PhantomData<fn(T)>,
}

/// One channel's end on the native side, which every clone shares.
pub(crate) struct Opened {
    /// Its number among the instance's channels.
    number: u64,
    mailbox: Arc<Mailbox>,
    /// Set once the page that the channel goes to is gone.
    closed: AtomicBool,
}

impl Opened {
    /// Returns its number among the instance's channels.
    pub(crate) fn number(&self) -> u64 {
        self.number
    }

    /// Closes the channel, whose page is gone, so each later send fails.
    #[cfg_attr(
        not(hapto_editor),
        expect(
            dead_code,
            reason = "only an exporter that shows an editor routes channels"
        )
    )]
    pub(crate) fn close(&self) {
        self.closed.store(true, Ordering::Release);
    }
}

impl Drop for Opened {
    fn drop(&mut self) {
        // Once the instance has ended, there is no page to tell.
        let _ = self.mailbox.send_back(Returned::End {
            channel: self.number,
        });
    }
}

impl<T: Serialize> Channel<T> {
    /// Sends `message` to the page, which hands it to the channel's
    /// `onmessage`. Once the page is gone, the message is dropped.
    ///
    /// The message crosses as the JSON text that serde writes for `T`,
    /// written once here, so an `f32` reaches the page as its own shortest
    /// text, as it does from a bound value or a command's result, and a
    /// non-finite float as `null`. A struct's fields come in the order that
    /// it declares them, and a map's keys in the order that it iterates them,
    /// so a `HashMap`'s order can change from one message to the next.
    ///
    /// # Errors
    ///
    /// [`SendError::Ended`] once the plugin's instance has ended, and
    /// [`SendError::Encode`] when `message` doesn't encode as JSON, as a map
    /// whose keys aren't strings doesn't.
    pub fn send(&self, message: T) -> Result<(), SendError> {
        let message = serde_json::value::to_raw_value(&message)
            .map_err(|error| SendError::Encode(error.to_string()))?;
        if self.opened.closed.load(Ordering::Acquire) && !self.opened.mailbox.is_closed() {
            return Ok(());
        }
        self.opened
            .mailbox
            .send_back(Returned::Message {
                channel: self.opened.number,
                message,
            })
            .map_err(|_| SendError::Ended)
    }
}

impl<T> Channel<T> {
    /// Whether the page that the channel goes to is gone, or the plugin's
    /// instance has ended, so a send reaches nobody. It turns `true` at the
    /// tick that finds the page gone as it hands it one of the channel's
    /// messages.
    pub fn is_closed(&self) -> bool {
        self.opened.closed.load(Ordering::Acquire) || self.opened.mailbox.is_closed()
    }

    /// Returns a new channel that sends through `mailbox`, numbered among its
    /// instance's channels.
    pub(crate) fn open(mailbox: &Arc<Mailbox>) -> Channel<T> {
        Channel {
            opened: Arc::new(Opened {
                number: mailbox.number(),
                mailbox: Arc::clone(mailbox),
                closed: AtomicBool::new(false),
            }),
            message: PhantomData,
        }
    }

    /// Returns its end on the native side, which every clone shares.
    pub(crate) fn opened(&self) -> &Arc<Opened> {
        &self.opened
    }
}

impl<T> Clone for Channel<T> {
    fn clone(&self) -> Self {
        Channel {
            opened: Arc::clone(&self.opened),
            message: PhantomData,
        }
    }
}

impl<T> fmt::Debug for Channel<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Channel")
            .field("number", &self.opened.number)
            .field("closed", &self.opened.closed.load(Ordering::Relaxed))
            .finish()
    }
}

/// Why a [`Channel`] sent nothing. Its text converts into a `String`, so `?`
/// passes it on from a command that returns `Result<T, String>`.
///
/// # Examples
///
/// ```
/// use hapto_host::ipc::SendError;
///
/// let text: String = SendError::Ended.into();
/// assert_eq!(text, "the plugin's instance has ended");
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SendError {
    /// The plugin's instance has ended, as when the host removed it.
    Ended,
    /// The message doesn't encode as JSON, and this is serde's reason.
    Encode(String),
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SendError::Ended => f.write_str("the plugin's instance has ended"),
            SendError::Encode(reason) => {
                write!(f, "a channel's message doesn't encode as JSON: {reason}")
            }
        }
    }
}

impl std::error::Error for SendError {}

impl From<SendError> for String {
    fn from(error: SendError) -> String {
        error.to_string()
    }
}

/// A channel as the page's arguments name it, `"__CHANNEL__:7"`, which is the
/// text that Tauri's JavaScript `Channel` serializes as. The number is the
/// page's own for the channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ChannelArg(pub(crate) u32);

/// What a channel's text starts with.
const PREFIX: &str = "__CHANNEL__:";

impl<'de> Deserialize<'de> for ChannelArg {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_str(ChannelText)
    }
}

/// Reads a channel's text.
struct ChannelText;

impl Visitor<'_> for ChannelText {
    type Value = ChannelArg;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "a channel, which the page passes as a `Channel` from @hapto/page, and a test \
             as the text \"__CHANNEL__:1\"",
        )
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<ChannelArg, E> {
        text.strip_prefix(PREFIX)
            .and_then(|number| number.parse().ok())
            .map(ChannelArg)
            .ok_or_else(|| de::Error::invalid_value(de::Unexpected::Str(text), &self))
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Arc;

    use super::{Channel, SendError};
    use crate::mailbox::{Mailbox, Returned};

    #[test]
    fn a_message_that_does_not_encode_fails_and_the_end_of_the_instance_fails_the_rest() {
        let mailbox = Arc::new(Mailbox::new::<()>());
        let channel = Channel::<HashMap<(u8, u8), u8>>::open(&mailbox);
        let keyed_by_pairs = HashMap::from([((1, 2), 3)]);
        assert!(matches!(
            channel.send(keyed_by_pairs),
            Err(SendError::Encode(_))
        ));
        assert_eq!(channel.send(HashMap::new()), Ok(()));
        assert!(!channel.is_closed());
        drop(mailbox.close());
        assert_eq!(channel.send(HashMap::new()), Err(SendError::Ended));
        assert!(channel.is_closed());
    }

    // Only an editor closes a channel whose page is gone.
    #[cfg(hapto_editor)]
    #[test]
    fn a_message_that_does_not_encode_fails_after_the_page_is_gone() {
        let mailbox = Arc::new(Mailbox::new::<()>());
        let channel = Channel::<HashMap<(u8, u8), u8>>::open(&mailbox);
        channel.opened().close();
        assert!(channel.is_closed());
        assert_eq!(channel.send(HashMap::new()), Ok(()), "dropped");
        let keyed_by_pairs = HashMap::from([((1, 2), 3)]);
        assert!(matches!(
            channel.send(keyed_by_pairs),
            Err(SendError::Encode(_))
        ));
    }

    #[test]
    fn a_message_crosses_as_the_json_text_that_serde_writes_for_it() {
        let mailbox = Arc::new(Mailbox::new::<()>());
        let channel = Channel::<[f32; 3]>::open(&mailbox);
        assert_eq!(channel.send([-23.4, 0.1, f32::NAN]), Ok(()));
        assert_eq!(
            channel.send([f32::INFINITY, f32::NEG_INFINITY, -6.02]),
            Ok(())
        );
        let texts: Vec<String> = mailbox
            .take_returned()
            .into_iter()
            .filter_map(|returned| match returned {
                Returned::Message { message, .. } => Some(message.get().to_owned()),
                _ => None,
            })
            .collect();
        // Through a `serde_json::Value`, -23.399999618530273,
        // 0.10000000149011612 and -6.019999980926514.
        assert_eq!(texts, ["[-23.4,0.1,null]", "[null,null,-6.02]"]);
    }
}
