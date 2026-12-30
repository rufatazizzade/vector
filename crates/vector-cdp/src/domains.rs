//! Typed parameter, result, and event definitions plus helper calls for core CDP domains.

/// Target domain types and helpers (`Target.*`).
pub mod target {
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use crate::error::CdpResult;
    use crate::protocol::{SessionId, TargetId};
    use crate::transport::CdpClient;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct TargetInfo {
        pub target_id: TargetId,
        #[serde(rename = "type")]
        pub target_type: String,
        pub title: String,
        pub url: String,
        pub attached: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub opener_id: Option<TargetId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub browser_context_id: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct GetTargetsResult {
        pub target_infos: Vec<TargetInfo>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CreateTargetParams {
        pub url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub width: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub height: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub browser_context_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub new_window: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub background: Option<bool>,
    }

    impl CreateTargetParams {
        pub fn new(url: impl Into<String>) -> Self {
            Self {
                url: url.into(),
                width: None,
                height: None,
                browser_context_id: None,
                new_window: None,
                background: None,
            }
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CreateTargetResult {
        pub target_id: TargetId,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct AttachToTargetParams {
        pub target_id: TargetId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub flatten: Option<bool>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct AttachToTargetResult {
        pub session_id: SessionId,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct DetachFromTargetParams {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub session_id: Option<SessionId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub target_id: Option<TargetId>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CloseTargetParams {
        pub target_id: TargetId,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CloseTargetResult {
        pub success: bool,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ActivateTargetParams {
        pub target_id: TargetId,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SetDiscoverTargetsParams {
        pub discover: bool,
    }

    pub async fn get_targets(client: &CdpClient) -> CdpResult<GetTargetsResult> {
        client.send_no_params("Target.getTargets", None).await
    }

    pub async fn create_target(
        client: &CdpClient,
        params: &CreateTargetParams,
    ) -> CdpResult<CreateTargetResult> {
        client.send("Target.createTarget", params, None).await
    }

    pub async fn attach_to_target(
        client: &CdpClient,
        target_id: &TargetId,
        flatten: bool,
    ) -> CdpResult<SessionId> {
        client.attach_to_target(target_id, flatten).await
    }

    pub async fn detach_from_target(
        client: &CdpClient,
        session_id: Option<&SessionId>,
        target_id: Option<&TargetId>,
    ) -> CdpResult<()> {
        client.detach_from_target(session_id, target_id).await
    }

    pub async fn close_target(
        client: &CdpClient,
        target_id: &TargetId,
    ) -> CdpResult<CloseTargetResult> {
        let params = CloseTargetParams {
            target_id: target_id.clone(),
        };
        client.send("Target.closeTarget", &params, None).await
    }

    pub async fn activate_target(client: &CdpClient, target_id: &TargetId) -> CdpResult<()> {
        let params = ActivateTargetParams {
            target_id: target_id.clone(),
        };
        let _: Value = client.send("Target.activateTarget", &params, None).await?;
        Ok(())
    }

    pub async fn set_discover_targets(client: &CdpClient, discover: bool) -> CdpResult<()> {
        let params = SetDiscoverTargetsParams { discover };
        let _: Value = client
            .send("Target.setDiscoverTargets", &params, None)
            .await?;
        Ok(())
    }
}

/// Page domain types and helpers (`Page.*`).
pub mod page {
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use crate::error::CdpResult;
    use crate::protocol::{FrameId, SessionId};
    use crate::transport::CdpClient;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct NavigateParams {
        pub url: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub referrer: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub frame_id: Option<FrameId>,
    }

    impl NavigateParams {
        pub fn new(url: impl Into<String>) -> Self {
            Self {
                url: url.into(),
                referrer: None,
                frame_id: None,
            }
        }
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct NavigateResult {
        pub frame_id: FrameId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub loader_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub error_text: Option<String>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ReloadParams {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub ignore_cache: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub script_to_evaluate_on_load: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Viewport {
        pub x: f64,
        pub y: f64,
        pub width: f64,
        pub height: f64,
        pub scale: f64,
    }

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CaptureScreenshotParams {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub format: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub quality: Option<u8>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub clip: Option<Viewport>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub from_surface: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub capture_beyond_viewport: Option<bool>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CaptureScreenshotResult {
        pub data: String,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Frame {
        pub id: FrameId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub parent_id: Option<FrameId>,
        pub loader_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub name: Option<String>,
        pub url: String,
        pub security_origin: String,
        pub mime_type: String,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct FrameTree {
        pub frame: Frame,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        pub child_frames: Vec<FrameTree>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct GetFrameTreeResult {
        pub frame_tree: FrameTree,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SetDocumentContentParams {
        pub frame_id: FrameId,
        pub html: String,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct LifecycleEvent {
        pub frame_id: FrameId,
        pub loader_id: String,
        pub name: String,
        pub timestamp: f64,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct StartScreencastParams {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub format: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub quality: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub max_width: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub max_height: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub every_nth_frame: Option<u32>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ScreencastFrameMetadata {
        pub offset_top: f64,
        pub page_scale_factor: f64,
        pub device_width: f64,
        pub device_height: f64,
        pub scroll_offset_x: f64,
        pub scroll_offset_y: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub timestamp: Option<f64>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ScreencastFrameEvent {
        pub data: String,
        pub metadata: ScreencastFrameMetadata,
        pub session_id: i64,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ScreencastFrameAckParams {
        pub session_id: i64,
    }

    pub async fn enable(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client.send_no_params("Page.enable", session_id).await?;
        Ok(())
    }

    pub async fn disable(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client.send_no_params("Page.disable", session_id).await?;
        Ok(())
    }

    pub async fn navigate(
        client: &CdpClient,
        params: &NavigateParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<NavigateResult> {
        client.send("Page.navigate", params, session_id).await
    }

    pub async fn reload(
        client: &CdpClient,
        params: &ReloadParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let _: Value = client.send("Page.reload", params, session_id).await?;
        Ok(())
    }

    pub async fn capture_screenshot(
        client: &CdpClient,
        params: &CaptureScreenshotParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<CaptureScreenshotResult> {
        client
            .send("Page.captureScreenshot", params, session_id)
            .await
    }

    pub async fn get_frame_tree(
        client: &CdpClient,
        session_id: Option<&SessionId>,
    ) -> CdpResult<GetFrameTreeResult> {
        client.send_no_params("Page.getFrameTree", session_id).await
    }

    pub async fn bring_to_front(
        client: &CdpClient,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let _: Value = client
            .send_no_params("Page.bringToFront", session_id)
            .await?;
        Ok(())
    }

    pub async fn set_document_content(
        client: &CdpClient,
        params: &SetDocumentContentParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let _: Value = client
            .send("Page.setDocumentContent", params, session_id)
            .await?;
        Ok(())
    }

    pub async fn start_screencast(
        client: &CdpClient,
        params: &StartScreencastParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let _: Value = client
            .send("Page.startScreencast", params, session_id)
            .await?;
        Ok(())
    }

    pub async fn stop_screencast(
        client: &CdpClient,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let _: Value = client
            .send_no_params("Page.stopScreencast", session_id)
            .await?;
        Ok(())
    }

    pub async fn screencast_frame_ack(
        client: &CdpClient,
        params: &ScreencastFrameAckParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let _: Value = client
            .send("Page.screencastFrameAck", params, session_id)
            .await?;
        Ok(())
    }
}

/// Runtime domain types and helpers (`Runtime.*`).
pub mod runtime {
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use crate::error::CdpResult;
    use crate::protocol::SessionId;
    use crate::transport::CdpClient;

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct EvaluateParams {
        pub expression: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub object_group: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub include_command_line_api: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub silent: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub context_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub return_by_value: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub generate_preview: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub await_promise: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub user_gesture: Option<bool>,
    }

    impl EvaluateParams {
        pub fn new(expression: impl Into<String>) -> Self {
            Self {
                expression: expression.into(),
                ..Self::default()
            }
        }
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RemoteObject {
        #[serde(rename = "type")]
        pub object_type: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub subtype: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub class_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub value: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub unserializable_value: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub description: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub object_id: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ExceptionDetails {
        pub exception_id: i64,
        pub text: String,
        pub line_number: i64,
        pub column_number: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub script_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub exception: Option<RemoteObject>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct EvaluateResult {
        pub result: RemoteObject,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub exception_details: Option<ExceptionDetails>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CallArgument {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub value: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub unserializable_value: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub object_id: Option<String>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CallFunctionOnParams {
        pub function_declaration: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub object_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub arguments: Option<Vec<CallArgument>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub silent: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub return_by_value: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub generate_preview: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub user_gesture: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub await_promise: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub execution_context_id: Option<i64>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ReleaseObjectParams {
        pub object_id: String,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ConsoleApiCalledEvent {
        #[serde(rename = "type")]
        pub call_type: String,
        pub args: Vec<RemoteObject>,
        pub execution_context_id: i64,
        pub timestamp: f64,
    }

    pub async fn enable(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client.send_no_params("Runtime.enable", session_id).await?;
        Ok(())
    }

    pub async fn disable(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client.send_no_params("Runtime.disable", session_id).await?;
        Ok(())
    }

    pub async fn evaluate(
        client: &CdpClient,
        params: &EvaluateParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<EvaluateResult> {
        client.send("Runtime.evaluate", params, session_id).await
    }

    pub async fn call_function_on(
        client: &CdpClient,
        params: &CallFunctionOnParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<EvaluateResult> {
        client
            .send("Runtime.callFunctionOn", params, session_id)
            .await
    }

    pub async fn release_object(
        client: &CdpClient,
        object_id: impl Into<String>,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let params = ReleaseObjectParams {
            object_id: object_id.into(),
        };
        let _: Value = client
            .send("Runtime.releaseObject", &params, session_id)
            .await?;
        Ok(())
    }
}

/// DOM domain types and helpers (`DOM.*`).
pub mod dom {
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use crate::domains::runtime::RemoteObject;
    use crate::error::CdpResult;
    use crate::protocol::{BackendNodeId, FrameId, SessionId};
    use crate::transport::CdpClient;

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Node {
        pub node_id: i64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub parent_id: Option<i64>,
        pub backend_node_id: BackendNodeId,
        pub node_type: i64,
        pub node_name: String,
        pub local_name: String,
        pub node_value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub child_node_count: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub children: Option<Vec<Node>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub attributes: Option<Vec<String>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub frame_id: Option<FrameId>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct GetDocumentParams {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub depth: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pierce: Option<bool>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct GetDocumentResult {
        pub root: Node,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct QuerySelectorParams {
        pub node_id: i64,
        pub selector: String,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct QuerySelectorResult {
        pub node_id: i64,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct QuerySelectorAllParams {
        pub node_id: i64,
        pub selector: String,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct QuerySelectorAllResult {
        pub node_ids: Vec<i64>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct DescribeNodeParams {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub node_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub backend_node_id: Option<BackendNodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub object_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub depth: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pierce: Option<bool>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct DescribeNodeResult {
        pub node: Node,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ResolveNodeParams {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub node_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub backend_node_id: Option<BackendNodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub object_group: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub execution_context_id: Option<i64>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ResolveNodeResult {
        pub object: RemoteObject,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct NodeReferenceParams {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub node_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub backend_node_id: Option<BackendNodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub object_id: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct BoxModel {
        pub content: Vec<f64>,
        pub padding: Vec<f64>,
        pub border: Vec<f64>,
        pub margin: Vec<f64>,
        pub width: i64,
        pub height: i64,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct GetBoxModelResult {
        pub model: BoxModel,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct GetOuterHtmlResult {
        #[serde(rename = "outerHTML")]
        pub outer_html: String,
    }

    pub async fn enable(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client.send_no_params("DOM.enable", session_id).await?;
        Ok(())
    }

    pub async fn disable(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client.send_no_params("DOM.disable", session_id).await?;
        Ok(())
    }

    pub async fn get_document(
        client: &CdpClient,
        params: &GetDocumentParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<GetDocumentResult> {
        client.send("DOM.getDocument", params, session_id).await
    }

    pub async fn query_selector(
        client: &CdpClient,
        params: &QuerySelectorParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<QuerySelectorResult> {
        client.send("DOM.querySelector", params, session_id).await
    }

    pub async fn query_selector_all(
        client: &CdpClient,
        params: &QuerySelectorAllParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<QuerySelectorAllResult> {
        client
            .send("DOM.querySelectorAll", params, session_id)
            .await
    }

    pub async fn describe_node(
        client: &CdpClient,
        params: &DescribeNodeParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<DescribeNodeResult> {
        client.send("DOM.describeNode", params, session_id).await
    }

    pub async fn resolve_node(
        client: &CdpClient,
        params: &ResolveNodeParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<ResolveNodeResult> {
        client.send("DOM.resolveNode", params, session_id).await
    }

    pub async fn get_box_model(
        client: &CdpClient,
        params: &NodeReferenceParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<GetBoxModelResult> {
        client.send("DOM.getBoxModel", params, session_id).await
    }

    pub async fn get_outer_html(
        client: &CdpClient,
        params: &NodeReferenceParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<GetOuterHtmlResult> {
        client.send("DOM.getOuterHTML", params, session_id).await
    }

    pub async fn focus(
        client: &CdpClient,
        params: &NodeReferenceParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let _: Value = client.send("DOM.focus", params, session_id).await?;
        Ok(())
    }
}

/// DOMSnapshot domain types and helpers (`DOMSnapshot.*`).
pub mod dom_snapshot {
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use crate::error::CdpResult;
    use crate::protocol::{BackendNodeId, SessionId};
    use crate::transport::CdpClient;

    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CaptureSnapshotParams {
        pub computed_styles: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub include_paint_order: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub include_dom_rects: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub include_blended_background_colors: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub include_text_color_opacities: Option<bool>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RareStringData {
        pub index: Vec<i64>,
        pub value: Vec<i64>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RareBooleanData {
        pub index: Vec<i64>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RareIntegerData {
        pub index: Vec<i64>,
        pub value: Vec<i64>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct NodeTreeSnapshot {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub parent_index: Option<Vec<i64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub node_type: Option<Vec<i64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub node_name: Option<Vec<i64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub node_value: Option<Vec<i64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub backend_node_id: Option<Vec<BackendNodeId>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub attributes: Option<Vec<Vec<i64>>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub text_value: Option<RareStringData>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub input_value: Option<RareStringData>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub input_checked: Option<RareBooleanData>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub option_selected: Option<RareBooleanData>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub content_document_index: Option<RareIntegerData>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub is_clickable: Option<RareBooleanData>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct LayoutTreeSnapshot {
        pub node_index: Vec<i64>,
        pub styles: Vec<Vec<i64>>,
        pub bounds: Vec<Vec<f64>>,
        pub text: Vec<i64>,
        pub stacking_contexts: RareBooleanData,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub paint_orders: Option<Vec<i64>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub offset_rects: Option<Vec<Vec<f64>>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub scroll_rects: Option<Vec<Vec<f64>>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub client_rects: Option<Vec<Vec<f64>>>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct DocumentSnapshot {
        #[serde(rename = "documentURL")]
        pub document_url: i64,
        pub title: i64,
        #[serde(rename = "baseURL")]
        pub base_url: i64,
        pub content_language: i64,
        pub encoding_name: i64,
        pub public_id: i64,
        pub system_id: i64,
        pub frame_id: i64,
        pub nodes: NodeTreeSnapshot,
        pub layout: LayoutTreeSnapshot,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub scroll_offset_x: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub scroll_offset_y: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub content_width: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub content_height: Option<f64>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CaptureSnapshotResult {
        pub documents: Vec<DocumentSnapshot>,
        pub strings: Vec<String>,
    }

    pub async fn enable(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client
            .send_no_params("DOMSnapshot.enable", session_id)
            .await?;
        Ok(())
    }

    pub async fn disable(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client
            .send_no_params("DOMSnapshot.disable", session_id)
            .await?;
        Ok(())
    }

    pub async fn capture_snapshot(
        client: &CdpClient,
        params: &CaptureSnapshotParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<CaptureSnapshotResult> {
        client
            .send("DOMSnapshot.captureSnapshot", params, session_id)
            .await
    }
}

/// Accessibility domain types and helpers (`Accessibility.*`).
pub mod accessibility {
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use crate::error::CdpResult;
    use crate::protocol::{BackendNodeId, FrameId, SessionId};
    use crate::transport::CdpClient;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct AxValue {
        #[serde(rename = "type")]
        pub value_type: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub value: Option<Value>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct AxProperty {
        pub name: String,
        pub value: AxValue,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct AxNode {
        pub node_id: String,
        pub ignored: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub role: Option<AxValue>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub chrome_role: Option<AxValue>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub name: Option<AxValue>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub description: Option<AxValue>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub value: Option<AxValue>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub properties: Option<Vec<AxProperty>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub parent_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub child_ids: Option<Vec<String>>,
        #[serde(
            rename = "backendDOMNodeId",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        pub backend_dom_node_id: Option<BackendNodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub frame_id: Option<FrameId>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct GetFullAxTreeParams {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub depth: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub frame_id: Option<FrameId>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct GetFullAxTreeResult {
        pub nodes: Vec<AxNode>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct GetPartialAxTreeParams {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub node_id: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub backend_node_id: Option<BackendNodeId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub object_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub fetch_relatives: Option<bool>,
    }

    pub async fn enable(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client
            .send_no_params("Accessibility.enable", session_id)
            .await?;
        Ok(())
    }

    pub async fn disable(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client
            .send_no_params("Accessibility.disable", session_id)
            .await?;
        Ok(())
    }

    pub async fn get_full_ax_tree(
        client: &CdpClient,
        params: &GetFullAxTreeParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<GetFullAxTreeResult> {
        client
            .send("Accessibility.getFullAXTree", params, session_id)
            .await
    }

    pub async fn get_partial_ax_tree(
        client: &CdpClient,
        params: &GetPartialAxTreeParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<GetFullAxTreeResult> {
        client
            .send("Accessibility.getPartialAXTree", params, session_id)
            .await
    }
}

/// Input domain types and helpers (`Input.*`).
pub mod input {
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use crate::error::CdpResult;
    use crate::protocol::SessionId;
    use crate::transport::CdpClient;

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "lowercase")]
    pub enum MouseButton {
        None,
        Left,
        Middle,
        Right,
        Back,
        Forward,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum MouseEventType {
        MousePressed,
        MouseReleased,
        MouseMoved,
        MouseWheel,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct DispatchMouseEventParams {
        #[serde(rename = "type")]
        pub event_type: MouseEventType,
        pub x: f64,
        pub y: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub modifiers: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub timestamp: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub button: Option<MouseButton>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub buttons: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub click_count: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub delta_x: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub delta_y: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub pointer_type: Option<String>,
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub enum KeyEventType {
        KeyDown,
        KeyUp,
        RawKeyDown,
        Char,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct DispatchKeyEventParams {
        #[serde(rename = "type")]
        pub event_type: KeyEventType,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub modifiers: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub timestamp: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub unmodified_text: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub key_identifier: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub code: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub key: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub windows_virtual_key_code: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub native_virtual_key_code: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub auto_repeat: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub is_keypad: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub is_system_key: Option<bool>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct InsertTextParams {
        pub text: String,
    }

    pub async fn dispatch_mouse_event(
        client: &CdpClient,
        params: &DispatchMouseEventParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let _: Value = client
            .send("Input.dispatchMouseEvent", params, session_id)
            .await?;
        Ok(())
    }

    pub async fn dispatch_key_event(
        client: &CdpClient,
        params: &DispatchKeyEventParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let _: Value = client
            .send("Input.dispatchKeyEvent", params, session_id)
            .await?;
        Ok(())
    }

    pub async fn insert_text(
        client: &CdpClient,
        text: impl Into<String>,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let params = InsertTextParams { text: text.into() };
        let _: Value = client.send("Input.insertText", &params, session_id).await?;
        Ok(())
    }
}

/// Network domain types and helpers (`Network.*`).
pub mod network {
    use std::collections::HashMap;

    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use crate::error::CdpResult;
    use crate::protocol::{FrameId, SessionId};
    use crate::transport::CdpClient;

    #[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct EnableParams {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub max_total_buffer_size: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub max_resource_buffer_size: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub max_post_data_size: Option<i64>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Request {
        pub url: String,
        pub method: String,
        pub headers: HashMap<String, Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub post_data: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub initial_priority: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Response {
        pub url: String,
        pub status: i64,
        pub status_text: String,
        pub headers: HashMap<String, Value>,
        pub mime_type: String,
        #[serde(
            rename = "remoteIPAddress",
            default,
            skip_serializing_if = "Option::is_none"
        )]
        pub remote_ip_address: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub remote_port: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub from_disk_cache: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub from_service_worker: Option<bool>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct RequestWillBeSentEvent {
        pub request_id: String,
        pub loader_id: String,
        #[serde(rename = "documentURL")]
        pub document_url: String,
        pub request: Request,
        pub timestamp: f64,
        pub wall_time: f64,
        pub initiator: Value,
        #[serde(default, rename = "type", skip_serializing_if = "Option::is_none")]
        pub resource_type: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ResponseReceivedEvent {
        pub request_id: String,
        pub loader_id: String,
        pub timestamp: f64,
        #[serde(rename = "type")]
        pub resource_type: String,
        pub response: Response,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub frame_id: Option<FrameId>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct LoadingFinishedEvent {
        pub request_id: String,
        pub timestamp: f64,
        pub encoded_data_length: f64,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct LoadingFailedEvent {
        pub request_id: String,
        pub timestamp: f64,
        #[serde(rename = "type")]
        pub resource_type: String,
        pub error_text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub canceled: Option<bool>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SetExtraHttpHeadersParams {
        pub headers: HashMap<String, String>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct GetResponseBodyParams {
        pub request_id: String,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct GetResponseBodyResult {
        pub body: String,
        pub base64_encoded: bool,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SetCacheDisabledParams {
        pub cache_disabled: bool,
    }

    pub async fn enable(
        client: &CdpClient,
        params: &EnableParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let _: Value = client.send("Network.enable", params, session_id).await?;
        Ok(())
    }

    pub async fn disable(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client.send_no_params("Network.disable", session_id).await?;
        Ok(())
    }

    pub async fn set_extra_http_headers(
        client: &CdpClient,
        headers: HashMap<String, String>,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let params = SetExtraHttpHeadersParams { headers };
        let _: Value = client
            .send("Network.setExtraHTTPHeaders", &params, session_id)
            .await?;
        Ok(())
    }

    pub async fn get_response_body(
        client: &CdpClient,
        request_id: impl Into<String>,
        session_id: Option<&SessionId>,
    ) -> CdpResult<GetResponseBodyResult> {
        let params = GetResponseBodyParams {
            request_id: request_id.into(),
        };
        client
            .send("Network.getResponseBody", &params, session_id)
            .await
    }

    pub async fn set_cache_disabled(
        client: &CdpClient,
        cache_disabled: bool,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let params = SetCacheDisabledParams { cache_disabled };
        let _: Value = client
            .send("Network.setCacheDisabled", &params, session_id)
            .await?;
        Ok(())
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct Cookie {
        pub name: String,
        pub value: String,
        pub domain: String,
        pub path: String,
        #[serde(default)]
        pub expires: f64,
        #[serde(default)]
        pub http_only: bool,
        #[serde(default)]
        pub secure: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub same_site: Option<String>,
    }

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct CookieParam {
        pub name: String,
        pub value: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub domain: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub expires: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub http_only: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub secure: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub same_site: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct GetAllCookiesResult {
        #[serde(default)]
        pub cookies: Vec<Cookie>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SetCookiesParams {
        pub cookies: Vec<CookieParam>,
    }

    pub async fn get_all_cookies(
        client: &CdpClient,
        session_id: Option<&SessionId>,
    ) -> CdpResult<Vec<Cookie>> {
        let res: GetAllCookiesResult = client
            .send_no_params("Network.getAllCookies", session_id)
            .await?;
        Ok(res.cookies)
    }

    pub async fn set_cookies(
        client: &CdpClient,
        cookies: Vec<CookieParam>,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let params = SetCookiesParams { cookies };
        let _: Value = client
            .send("Network.setCookies", &params, session_id)
            .await?;
        Ok(())
    }
}

/// Emulation domain types and helpers (`Emulation.*`).
pub mod emulation {
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use crate::error::CdpResult;
    use crate::protocol::SessionId;
    use crate::transport::CdpClient;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SetDeviceMetricsOverrideParams {
        pub width: i64,
        pub height: i64,
        pub device_scale_factor: f64,
        pub mobile: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub screen_width: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub screen_height: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub position_x: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub position_y: Option<i64>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SetUserAgentOverrideParams {
        pub user_agent: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub accept_language: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub platform: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SetTimezoneOverrideParams {
        pub timezone_id: String,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SetLocaleOverrideParams {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub locale: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SetTouchEmulationEnabledParams {
        pub enabled: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub max_touch_points: Option<i64>,
    }

    pub async fn set_device_metrics_override(
        client: &CdpClient,
        params: &SetDeviceMetricsOverrideParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let _: Value = client
            .send("Emulation.setDeviceMetricsOverride", params, session_id)
            .await?;
        Ok(())
    }

    pub async fn clear_device_metrics_override(
        client: &CdpClient,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let _: Value = client
            .send_no_params("Emulation.clearDeviceMetricsOverride", session_id)
            .await?;
        Ok(())
    }

    pub async fn set_user_agent_override(
        client: &CdpClient,
        params: &SetUserAgentOverrideParams,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let _: Value = client
            .send("Emulation.setUserAgentOverride", params, session_id)
            .await?;
        Ok(())
    }

    pub async fn set_timezone_override(
        client: &CdpClient,
        timezone_id: impl Into<String>,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let params = SetTimezoneOverrideParams {
            timezone_id: timezone_id.into(),
        };
        let _: Value = client
            .send("Emulation.setTimezoneOverride", &params, session_id)
            .await?;
        Ok(())
    }

    pub async fn set_locale_override(
        client: &CdpClient,
        locale: Option<String>,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let params = SetLocaleOverrideParams { locale };
        let _: Value = client
            .send("Emulation.setLocaleOverride", &params, session_id)
            .await?;
        Ok(())
    }

    pub async fn set_touch_emulation_enabled(
        client: &CdpClient,
        enabled: bool,
        max_touch_points: Option<i64>,
        session_id: Option<&SessionId>,
    ) -> CdpResult<()> {
        let params = SetTouchEmulationEnabledParams {
            enabled,
            max_touch_points,
        };
        let _: Value = client
            .send("Emulation.setTouchEmulationEnabled", &params, session_id)
            .await?;
        Ok(())
    }
}

/// Log domain types and helpers (`Log.*`).
pub mod log {
    use serde::{Deserialize, Serialize};
    use serde_json::Value;

    use crate::error::CdpResult;
    use crate::protocol::SessionId;
    use crate::transport::CdpClient;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct LogEntry {
        pub source: String,
        pub level: String,
        pub text: String,
        pub timestamp: f64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub url: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub line_number: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub network_request_id: Option<String>,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct EntryAddedEvent {
        pub entry: LogEntry,
    }

    pub async fn enable(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client.send_no_params("Log.enable", session_id).await?;
        Ok(())
    }

    pub async fn disable(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client.send_no_params("Log.disable", session_id).await?;
        Ok(())
    }

    pub async fn clear(client: &CdpClient, session_id: Option<&SessionId>) -> CdpResult<()> {
        let _: Value = client.send_no_params("Log.clear", session_id).await?;
        Ok(())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::protocol::{BackendNodeId, FrameId, TargetId};

    #[test]
    fn target_info_uses_type_rename_and_camel_case() {
        let raw = json!({
            "targetId": "T1",
            "type": "page",
            "title": "Example",
            "url": "https://example.com",
            "attached": true
        });
        let info: target::TargetInfo = serde_json::from_value(raw).unwrap();
        assert_eq!(info.target_id, TargetId::from("T1"));
        assert_eq!(info.target_type, "page");
        assert!(info.attached);
        assert!(info.opener_id.is_none());
    }

    #[test]
    fn page_navigate_params_and_result_roundtrip() {
        let params = page::NavigateParams::new("https://example.org");
        let val = serde_json::to_value(&params).unwrap();
        assert_eq!(val, json!({ "url": "https://example.org" }));

        let res: page::NavigateResult =
            serde_json::from_value(json!({ "frameId": "F123", "loaderId": "L1" })).unwrap();
        assert_eq!(res.frame_id, FrameId::from("F123"));
        assert_eq!(res.loader_id.as_deref(), Some("L1"));
        assert_eq!(res.error_text, None);
    }

    #[test]
    fn runtime_evaluate_result_handles_exception_details() {
        let raw = json!({
            "result": { "type": "object", "subtype": "error", "description": "ReferenceError" },
            "exceptionDetails": {
                "exceptionId": 1,
                "text": "Uncaught",
                "lineNumber": 0,
                "columnNumber": 0
            }
        });
        let evaluated: runtime::EvaluateResult = serde_json::from_value(raw).unwrap();
        assert_eq!(evaluated.result.object_type, "object");
        assert_eq!(evaluated.result.subtype.as_deref(), Some("error"));
        assert!(evaluated.exception_details.is_some());
    }

    #[test]
    fn dom_and_ax_node_deserialize_backend_node_id() {
        let dom_node: dom::Node = serde_json::from_value(json!({
            "nodeId": 2,
            "backendNodeId": 99,
            "nodeType": 1,
            "nodeName": "BUTTON",
            "localName": "button",
            "nodeValue": ""
        }))
        .unwrap();
        assert_eq!(dom_node.backend_node_id, BackendNodeId::new(99));

        let ax_node: accessibility::AxNode = serde_json::from_value(json!({
            "nodeId": "ax-1",
            "ignored": false,
            "role": { "type": "role", "value": "button" },
            "name": { "type": "computedString", "value": "Submit" },
            "backendDOMNodeId": 99
        }))
        .unwrap();
        assert_eq!(ax_node.backend_dom_node_id, Some(BackendNodeId::new(99)));
    }

    #[test]
    fn input_mouse_and_key_event_serialization() {
        let mouse = input::DispatchMouseEventParams {
            event_type: input::MouseEventType::MousePressed,
            x: 120.5,
            y: 45.0,
            modifiers: None,
            timestamp: None,
            button: Some(input::MouseButton::Left),
            buttons: None,
            click_count: Some(1),
            delta_x: None,
            delta_y: None,
            pointer_type: Some("mouse".to_owned()),
        };
        let mouse_json = serde_json::to_value(&mouse).unwrap();
        assert_eq!(mouse_json["type"], "mousePressed");
        assert_eq!(mouse_json["button"], "left");
        assert_eq!(mouse_json["clickCount"], 1);

        let key = input::DispatchKeyEventParams {
            event_type: input::KeyEventType::KeyDown,
            modifiers: None,
            timestamp: None,
            text: Some("a".to_owned()),
            unmodified_text: None,
            key_identifier: None,
            code: Some("KeyA".to_owned()),
            key: Some("a".to_owned()),
            windows_virtual_key_code: None,
            native_virtual_key_code: None,
            auto_repeat: None,
            is_keypad: None,
            is_system_key: None,
        };
        let key_json = serde_json::to_value(&key).unwrap();
        assert_eq!(key_json["type"], "keyDown");
        assert_eq!(key_json["code"], "KeyA");
    }

    #[test]
    fn network_and_log_events_deserialize() {
        let finished: network::LoadingFinishedEvent = serde_json::from_value(json!({
            "requestId": "req-1",
            "timestamp": 100.25,
            "encodedDataLength": 2048.0
        }))
        .unwrap();
        assert_eq!(finished.request_id, "req-1");

        let entry_added: log::EntryAddedEvent = serde_json::from_value(json!({
            "entry": {
                "source": "network",
                "level": "error",
                "text": "404 Not Found",
                "timestamp": 1700000000.0
            }
        }))
        .unwrap();
        assert_eq!(entry_added.entry.level, "error");
        assert_eq!(entry_added.entry.text, "404 Not Found");
    }
}
