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

pub(super) struct OpenedProcessRequests(
    pub(super) ProcessRequestSenders,
    pub(super)  (
        RuntimeInbox<CreateRequest>,
        RuntimeInbox<SubscribeRequest>,
        RuntimeInbox<SubscribeOutputRequest>,
        RuntimeInbox<InputRequest>,
        RuntimeInbox<DirectoryRequest>,
        RuntimeInbox<MouseWheelRequest>,
        RuntimeInbox<ScrollWindowRequest>,
        RuntimeInbox<ResizeRequest>,
        RuntimeInbox<ListRequest>,
        RuntimeInbox<RemoveRequest>,
        RuntimeInbox<KillRequest>,
        RuntimeInbox<SnapshotRequest>,
        RuntimeInbox<SetSelectionRequest>,
        RuntimeInbox<ExtendSelectionRequest>,
        RuntimeInbox<SelectWordRequest>,
    ),
);

impl From<()> for OpenedProcessRequests {
    fn from((): ()) -> Self {
        let (create, create_rx) = mpsc::unbounded_channel();
        let (subscribe, subscribe_rx) = mpsc::unbounded_channel();
        let (subscribe_output, subscribe_output_rx) = mpsc::unbounded_channel();
        let (input, input_rx) = mpsc::unbounded_channel();
        let (directory, directory_rx) = mpsc::unbounded_channel();
        let (mouse_wheel, mouse_wheel_rx) = mpsc::unbounded_channel();
        let (scroll_window, scroll_window_rx) = mpsc::unbounded_channel();
        let (resize, resize_rx) = mpsc::unbounded_channel();
        let (list, list_rx) = mpsc::unbounded_channel();
        let (remove, remove_rx) = mpsc::unbounded_channel();
        let (kill, kill_rx) = mpsc::unbounded_channel();
        let (snapshot, snapshot_rx) = mpsc::unbounded_channel();
        let (set_selection, set_selection_rx) = mpsc::unbounded_channel();
        let (extend_selection, extend_selection_rx) = mpsc::unbounded_channel();
        let (select_word, select_word_rx) = mpsc::unbounded_channel();
        Self(
            ProcessRequestSenders {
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
                RuntimeInbox(create_rx),
                RuntimeInbox(subscribe_rx),
                RuntimeInbox(subscribe_output_rx),
                RuntimeInbox(input_rx),
                RuntimeInbox(directory_rx),
                RuntimeInbox(mouse_wheel_rx),
                RuntimeInbox(scroll_window_rx),
                RuntimeInbox(resize_rx),
                RuntimeInbox(list_rx),
                RuntimeInbox(remove_rx),
                RuntimeInbox(kill_rx),
                RuntimeInbox(snapshot_rx),
                RuntimeInbox(set_selection_rx),
                RuntimeInbox(extend_selection_rx),
                RuntimeInbox(select_word_rx),
            ),
        )
    }
}

#[cfg(any(test, debug_assertions))]
pub(super) struct OpenedProcessQueries(
    pub(super) ProcessQuerySenders,
    pub(super)  (
        RuntimeInbox<SelectLineRequest>,
        RuntimeInbox<SelectionTextRequest>,
        RuntimeInbox<EnterCopyModeRequest>,
        RuntimeInbox<ExitCopyModeRequest>,
        RuntimeInbox<CopyModeRequest>,
        RuntimeInbox<ShutdownRequest>,
        RuntimeInbox<CountRequest>,
        RuntimeInbox<OutputRequest>,
        RuntimeInbox<CaptureRequest>,
        RuntimeInbox<TranscriptRequest>,
        RuntimeInbox<CommandExitRequest>,
        RuntimeInbox<RunCompletionRequest>,
        RuntimeInbox<ExitCodeRequest>,
        RuntimeInbox<FeedOutputRequest>,
        RuntimeInbox<IsCopyModeRequest>,
    ),
);

#[cfg(not(any(test, debug_assertions)))]
pub(super) struct OpenedProcessQueries(
    pub(super) ProcessQuerySenders,
    pub(super)  (
        RuntimeInbox<SelectLineRequest>,
        RuntimeInbox<SelectionTextRequest>,
        RuntimeInbox<EnterCopyModeRequest>,
        RuntimeInbox<ExitCopyModeRequest>,
        RuntimeInbox<CopyModeRequest>,
        RuntimeInbox<ShutdownRequest>,
        RuntimeInbox<CountRequest>,
        RuntimeInbox<OutputRequest>,
        RuntimeInbox<CaptureRequest>,
        RuntimeInbox<TranscriptRequest>,
        RuntimeInbox<CommandExitRequest>,
        RuntimeInbox<RunCompletionRequest>,
        RuntimeInbox<ExitCodeRequest>,
    ),
);

impl From<()> for OpenedProcessQueries {
    fn from((): ()) -> Self {
        let (select_line, select_line_rx) = mpsc::unbounded_channel();
        let (selection_text, selection_text_rx) = mpsc::unbounded_channel();
        let (enter_copy_mode, enter_copy_mode_rx) = mpsc::unbounded_channel();
        let (exit_copy_mode, exit_copy_mode_rx) = mpsc::unbounded_channel();
        let (copy_mode, copy_mode_rx) = mpsc::unbounded_channel();
        let (shutdown, shutdown_rx) = mpsc::unbounded_channel();
        let (count, count_rx) = mpsc::unbounded_channel();
        let (output, output_rx) = mpsc::unbounded_channel();
        let (capture, capture_rx) = mpsc::unbounded_channel();
        let (transcript, transcript_rx) = mpsc::unbounded_channel();
        let (command_exit, command_exit_rx) = mpsc::unbounded_channel();
        let (run_completion, run_completion_rx) = mpsc::unbounded_channel();
        let (exit_code, exit_code_rx) = mpsc::unbounded_channel();
        #[cfg(any(test, debug_assertions))]
        let (feed_output, feed_output_rx) = mpsc::unbounded_channel();
        #[cfg(any(test, debug_assertions))]
        let (is_copy_mode, is_copy_mode_rx) = mpsc::unbounded_channel();
        let senders = ProcessQuerySenders {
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
            RuntimeInbox(select_line_rx),
            RuntimeInbox(selection_text_rx),
            RuntimeInbox(enter_copy_mode_rx),
            RuntimeInbox(exit_copy_mode_rx),
            RuntimeInbox(copy_mode_rx),
            RuntimeInbox(shutdown_rx),
            RuntimeInbox(count_rx),
            RuntimeInbox(output_rx),
            RuntimeInbox(capture_rx),
            RuntimeInbox(transcript_rx),
            RuntimeInbox(command_exit_rx),
            RuntimeInbox(run_completion_rx),
            RuntimeInbox(exit_code_rx),
            RuntimeInbox(feed_output_rx),
            RuntimeInbox(is_copy_mode_rx),
        );
        #[cfg(not(any(test, debug_assertions)))]
        let inboxes = (
            RuntimeInbox(select_line_rx),
            RuntimeInbox(selection_text_rx),
            RuntimeInbox(enter_copy_mode_rx),
            RuntimeInbox(exit_copy_mode_rx),
            RuntimeInbox(copy_mode_rx),
            RuntimeInbox(shutdown_rx),
            RuntimeInbox(count_rx),
            RuntimeInbox(output_rx),
            RuntimeInbox(capture_rx),
            RuntimeInbox(transcript_rx),
            RuntimeInbox(command_exit_rx),
            RuntimeInbox(run_completion_rx),
            RuntimeInbox(exit_code_rx),
        );
        Self(senders, inboxes)
    }
}
