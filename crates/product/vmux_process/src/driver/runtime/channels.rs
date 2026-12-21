use bevy_ecs::prelude::*;
use tokio::sync::mpsc;

use super::requests::{
    CaptureRequest, CommandExitRequest, CopyModeRequest, CountRequest, CreateRequest,
    DirectoryRequest, EnterCopyModeRequest, ExitCodeRequest, ExitCopyModeRequest,
    ExtendSelectionRequest, InputRequest, KillRequest, ListRequest, MouseWheelRequest,
    OutputRequest, RemoveRequest, ResizeRequest, RunCompletionRequest, RuntimeInbox,
    ScrollWindowRequest, SelectLineRequest, SelectWordRequest, SelectionTextRequest,
    SetSelectionRequest, ShutdownRequest, SnapshotRequest, SubscribeOutputRequest,
    SubscribeRequest, TranscriptRequest,
};
#[cfg(any(test, debug_assertions))]
use super::requests::{FeedOutputRequest, IsCopyModeRequest};

pub(super) struct ProcessRequestSenders {
    pub(super) create: mpsc::UnboundedSender<CreateRequest>,
    pub(super) subscribe: mpsc::UnboundedSender<SubscribeRequest>,
    pub(super) subscribe_output: mpsc::UnboundedSender<SubscribeOutputRequest>,
    pub(super) input: mpsc::UnboundedSender<InputRequest>,
    pub(super) directory: mpsc::UnboundedSender<DirectoryRequest>,
    pub(super) mouse_wheel: mpsc::UnboundedSender<MouseWheelRequest>,
    pub(super) scroll_window: mpsc::UnboundedSender<ScrollWindowRequest>,
    pub(super) resize: mpsc::UnboundedSender<ResizeRequest>,
    pub(super) list: mpsc::UnboundedSender<ListRequest>,
    pub(super) remove: mpsc::UnboundedSender<RemoveRequest>,
    pub(super) kill: mpsc::UnboundedSender<KillRequest>,
    pub(super) snapshot: mpsc::UnboundedSender<SnapshotRequest>,
    pub(super) set_selection: mpsc::UnboundedSender<SetSelectionRequest>,
    pub(super) extend_selection: mpsc::UnboundedSender<ExtendSelectionRequest>,
    pub(super) select_word: mpsc::UnboundedSender<SelectWordRequest>,
}

pub(super) struct ProcessQuerySenders {
    pub(super) select_line: mpsc::UnboundedSender<SelectLineRequest>,
    pub(super) selection_text: mpsc::UnboundedSender<SelectionTextRequest>,
    pub(super) enter_copy_mode: mpsc::UnboundedSender<EnterCopyModeRequest>,
    pub(super) exit_copy_mode: mpsc::UnboundedSender<ExitCopyModeRequest>,
    pub(super) copy_mode: mpsc::UnboundedSender<CopyModeRequest>,
    pub(super) shutdown: mpsc::UnboundedSender<ShutdownRequest>,
    pub(super) count: mpsc::UnboundedSender<CountRequest>,
    pub(super) output: mpsc::UnboundedSender<OutputRequest>,
    pub(super) capture: mpsc::UnboundedSender<CaptureRequest>,
    pub(super) transcript: mpsc::UnboundedSender<TranscriptRequest>,
    pub(super) command_exit: mpsc::UnboundedSender<CommandExitRequest>,
    pub(super) run_completion: mpsc::UnboundedSender<RunCompletionRequest>,
    pub(super) exit_code: mpsc::UnboundedSender<ExitCodeRequest>,
    #[cfg(any(test, debug_assertions))]
    pub(super) feed_output: mpsc::UnboundedSender<FeedOutputRequest>,
    #[cfg(any(test, debug_assertions))]
    pub(super) is_copy_mode: mpsc::UnboundedSender<IsCopyModeRequest>,
}

impl ProcessRequestSenders {
    fn channel<T: Send + Sync + 'static>() -> (mpsc::UnboundedSender<T>, RuntimeInbox<T>) {
        let (sender, receiver) = mpsc::unbounded_channel();
        (sender, RuntimeInbox(receiver))
    }

    pub(super) fn open() -> (Self, impl Bundle) {
        let (create, create_inbox) = Self::channel();
        let (subscribe, subscribe_inbox) = Self::channel();
        let (subscribe_output, subscribe_output_inbox) = Self::channel();
        let (input, input_inbox) = Self::channel();
        let (directory, directory_inbox) = Self::channel();
        let (mouse_wheel, mouse_wheel_inbox) = Self::channel();
        let (scroll_window, scroll_window_inbox) = Self::channel();
        let (resize, resize_inbox) = Self::channel();
        let (list, list_inbox) = Self::channel();
        let (remove, remove_inbox) = Self::channel();
        let (kill, kill_inbox) = Self::channel();
        let (snapshot, snapshot_inbox) = Self::channel();
        let (set_selection, set_selection_inbox) = Self::channel();
        let (extend_selection, extend_selection_inbox) = Self::channel();
        let (select_word, select_word_inbox) = Self::channel();
        (
            Self {
                create,
                subscribe,
                subscribe_output,
                input,
                directory,
                mouse_wheel,
                scroll_window,
                resize,
                list,
                remove,
                kill,
                snapshot,
                set_selection,
                extend_selection,
                select_word,
            },
            (
                create_inbox,
                subscribe_inbox,
                subscribe_output_inbox,
                input_inbox,
                directory_inbox,
                mouse_wheel_inbox,
                scroll_window_inbox,
                resize_inbox,
                list_inbox,
                remove_inbox,
                kill_inbox,
                snapshot_inbox,
                set_selection_inbox,
                extend_selection_inbox,
                select_word_inbox,
            ),
        )
    }
}

impl ProcessQuerySenders {
    fn channel<T: Send + Sync + 'static>() -> (mpsc::UnboundedSender<T>, RuntimeInbox<T>) {
        let (sender, receiver) = mpsc::unbounded_channel();
        (sender, RuntimeInbox(receiver))
    }

    pub(super) fn open() -> (Self, impl Bundle) {
        let (select_line, select_line_inbox) = Self::channel();
        let (selection_text, selection_text_inbox) = Self::channel();
        let (enter_copy_mode, enter_copy_mode_inbox) = Self::channel();
        let (exit_copy_mode, exit_copy_mode_inbox) = Self::channel();
        let (copy_mode, copy_mode_inbox) = Self::channel();
        let (shutdown, shutdown_inbox) = Self::channel();
        let (count, count_inbox) = Self::channel();
        let (output, output_inbox) = Self::channel();
        let (capture, capture_inbox) = Self::channel();
        let (transcript, transcript_inbox) = Self::channel();
        let (command_exit, command_exit_inbox) = Self::channel();
        let (run_completion, run_completion_inbox) = Self::channel();
        let (exit_code, exit_code_inbox) = Self::channel();
        #[cfg(any(test, debug_assertions))]
        let (feed_output, feed_output_inbox) = Self::channel();
        #[cfg(any(test, debug_assertions))]
        let (is_copy_mode, is_copy_mode_inbox) = Self::channel();
        let senders = Self {
            select_line,
            selection_text,
            enter_copy_mode,
            exit_copy_mode,
            copy_mode,
            shutdown,
            count,
            output,
            capture,
            transcript,
            command_exit,
            run_completion,
            exit_code,
            #[cfg(any(test, debug_assertions))]
            feed_output,
            #[cfg(any(test, debug_assertions))]
            is_copy_mode,
        };
        #[cfg(any(test, debug_assertions))]
        let inboxes = (
            select_line_inbox,
            selection_text_inbox,
            enter_copy_mode_inbox,
            exit_copy_mode_inbox,
            copy_mode_inbox,
            shutdown_inbox,
            count_inbox,
            output_inbox,
            capture_inbox,
            transcript_inbox,
            command_exit_inbox,
            run_completion_inbox,
            exit_code_inbox,
            feed_output_inbox,
            is_copy_mode_inbox,
        );
        #[cfg(not(any(test, debug_assertions)))]
        let inboxes = (
            select_line_inbox,
            selection_text_inbox,
            enter_copy_mode_inbox,
            exit_copy_mode_inbox,
            copy_mode_inbox,
            shutdown_inbox,
            count_inbox,
            output_inbox,
            capture_inbox,
            transcript_inbox,
            command_exit_inbox,
            run_completion_inbox,
            exit_code_inbox,
        );
        (senders, inboxes)
    }
}
