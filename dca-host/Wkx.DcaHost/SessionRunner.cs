using System.Collections.Concurrent;
using System.Net.WebSockets;
using System.Text;
using System.Text.Json;
using System.Threading.Channels;
using Wkx.EtsShim;
using Wkx.UiShim;

namespace Wkx.DcaHost;

/// <summary>
/// Manages one attached DCA bridge session: unpacks the <c>.etsapp</c>, renders the virtual UI tree,
/// streams <c>ui_tree</c> updates over WebSocket, and handles browser interactions &amp; KNX bus calls.
/// </summary>
public sealed class SessionRunner
{
    private readonly WkxApiClient _api;
    private readonly DcaSessionInfoDto _sessionInfo;

    public SessionRunner(WkxApiClient api, DcaSessionInfoDto sessionInfo)
    {
        _api = api;
        _sessionInfo = sessionInfo;
    }

    public async Task RunAsync(CancellationToken ct)
    {
        var shortSessionId = _sessionInfo.SessionId.Length > 8
            ? _sessionInfo.SessionId[..8]
            : _sessionInfo.SessionId;
        void Log(string message) =>
            Console.WriteLine($"[dca-host] [{DateTime.Now:HH:mm:ss.fff}] [{shortSessionId}] {message}");

        using var ws = new ClientWebSocket();
        using var sendLock = new SemaphoreSlim(1, 1);
        var uri = _api.BuildHostWebSocketUri(_sessionInfo.SessionId);
        await ws.ConnectAsync(uri, ct);
        Log($"Connected to session {_sessionInfo.SessionId} (device {_sessionInfo.DeviceId}, app {_sessionInfo.AppId})");

        async Task SendRawAsync(string payload, CancellationToken token)
        {
            if (ws.State != WebSocketState.Open) return;
            await sendLock.WaitAsync(token);
            try
            {
                if (ws.State == WebSocketState.Open)
                {
                    await SendTextAsync(ws, payload, token);
                }
            }
            catch (OperationCanceledException)
            {
            }
            catch (WebSocketException)
            {
            }
            finally
            {
                sendLock.Release();
            }
        }

        Task SendJsonAsync(object payload, CancellationToken token)
            => SendRawAsync(JsonSerializer.Serialize(payload), token);

        var pendingDialogs = new ConcurrentDictionary<string, TaskCompletionSource<string>>(StringComparer.Ordinal);
        var pendingFileDialogs = new ConcurrentDictionary<string, TaskCompletionSource<FileDialogClientResponse>>(StringComparer.Ordinal);
        var openModalCloseActions = new ConcurrentDictionary<string, Action>(StringComparer.Ordinal);
        var sessionTempDir = Path.Combine(Path.GetTempPath(), "wkx-dca-files", _sessionInfo.SessionId);

        try
        {
            var archiveBytes = await _api.DownloadDcaArchiveAsync(_sessionInfo.AppId, ct);
            var deviceInfo = await _api.GetDeviceDcaInfoAsync(_sessionInfo.DeviceId, ct);

            Func<Task>? sendTreeCallback = null;
            Func<string, string, Task> sendToast = (message, level) =>
            {
                Log($"Toast [{level}]: {message}");
                if (ws.State != WebSocketState.Open) return Task.CompletedTask;
                return SendJsonAsync(new { type = "toast", message, level }, ct);
            };
            Action notifyBinaryChanged = () =>
            {
                Log("BinaryData changed -> notifying browser");
                if (ws.State == WebSocketState.Open)
                {
                    _ = SendRawAsync("{\"type\":\"binary_data_changed\"}", ct);
                }
            };
            Func<string, string, string[], string, Task<string>> showDialogAsync = async (title, message, buttons, icon) =>
            {
                if (ws.State != WebSocketState.Open)
                {
                    return buttons.FirstOrDefault() ?? "OK";
                }
                var dialogId = Guid.NewGuid().ToString("N");
                var tcs = new TaskCompletionSource<string>(TaskCreationOptions.RunContinuationsAsynchronously);
                pendingDialogs[dialogId] = tcs;
                Log($"Dialog [{icon}] '{title}': {message.Replace('\n', ' ')} -> buttons=[{string.Join(", ", buttons)}]");
                try
                {
                    await SendJsonAsync(new
                    {
                        type = "dialog",
                        dialog_id = dialogId,
                        title,
                        message,
                        buttons,
                        icon,
                    }, ct);

                    using var reg = ct.Register(() => tcs.TrySetCanceled(ct));
                    var answer = await tcs.Task;
                    Log($"Dialog {dialogId[..8]} response => '{answer}'");
                    return answer;
                }
                catch (OperationCanceledException)
                {
                    return buttons.Contains("Cancel") ? "Cancel"
                        : buttons.Contains("No") ? "No"
                        : buttons.FirstOrDefault() ?? "OK";
                }
                finally
                {
                    pendingDialogs.TryRemove(dialogId, out _);
                    _ = SendJsonAsync(new { type = "dialog_close", dialog_id = dialogId }, CancellationToken.None);
                }
            };
            VirtualUiSession? uiRef = null;
            Action<string, string, UiControl?, Action> onModalWindowOpen = (windowId, title, root, closeAction) =>
            {
                openModalCloseActions[windowId] = closeAction;
                Log($"ModalWindow open {windowId[..Math.Min(8, windowId.Length)]} '{title}'");
                if (uiRef is not null)
                {
                    var payload = uiRef.SerializeModalWindowMessage(windowId, title, root);
                    _ = SendRawAsync(payload, ct);
                }
            };
            Action<string> onModalWindowClose = windowId =>
            {
                openModalCloseActions.TryRemove(windowId, out _);
                uiRef?.UnregisterModalRoot(windowId);
                Log($"ModalWindow close {windowId[..Math.Min(8, windowId.Length)]}");
                _ = SendJsonAsync(new
                {
                    type = "modal_window_close",
                    window_id = windowId,
                }, CancellationToken.None);
            };
            Func<DcaFileDialogRequest, Task<DcaFileDialogResult>> showFileDialogAsync = async req =>
            {
                if (ws.State != WebSocketState.Open)
                {
                    return new DcaFileDialogResult(false, null, null);
                }

                var dialogId = Guid.NewGuid().ToString("N");
                var ext = ResolveDefaultExtension(req.DefaultExt, req.Filter);
                var suggestedName = !string.IsNullOrWhiteSpace(req.SuggestedFileName)
                    ? req.SuggestedFileName
                    : string.Equals(req.Mode, "save", StringComparison.Ordinal)
                        ? (string.IsNullOrEmpty(ext) ? "export.bin" : $"export.{ext}")
                        : string.Empty;
                var title = !string.IsNullOrWhiteSpace(req.Title)
                    ? req.Title
                    : req.Mode switch
                    {
                        "open" => "Open File",
                        "folder" => "Select Folder",
                        _ => "Save File",
                    };

                var tcs = new TaskCompletionSource<FileDialogClientResponse>(TaskCreationOptions.RunContinuationsAsynchronously);
                pendingFileDialogs[dialogId] = tcs;
                Log($"FileDialog [{req.Mode}] '{title}' suggested='{suggestedName}' filter='{req.Filter}'");

                try
                {
                    await SendJsonAsync(new
                    {
                        type = "file_dialog",
                        dialog_id = dialogId,
                        mode = req.Mode,
                        title,
                        filter = req.Filter,
                        default_ext = ext,
                        suggested_filename = suggestedName,
                    }, ct);

                    using var reg = ct.Register(() => tcs.TrySetCanceled(ct));
                    var response = await tcs.Task;
                    if (!response.Accepted)
                    {
                        Log($"FileDialog {dialogId[..8]} canceled");
                        return new DcaFileDialogResult(false, null, null);
                    }

                    Directory.CreateDirectory(sessionTempDir);
                    if (string.Equals(req.Mode, "folder", StringComparison.Ordinal))
                    {
                        var folderPath = Path.Combine(sessionTempDir, $"folder_{dialogId[..8]}");
                        Directory.CreateDirectory(folderPath);
                        var writtenCount = 0;
                        if (response.Files is { Count: > 0 } uploadedFiles)
                        {
                            foreach (var uf in uploadedFiles)
                            {
                                var relParts = (uf.FileName ?? string.Empty)
                                    .Replace('\\', '/')
                                    .Split('/', StringSplitOptions.RemoveEmptyEntries)
                                    .Where(p => p != "." && p != "..")
                                    .ToArray();
                                if (relParts.Length == 0) continue;
                                var safeLeaf = SanitizeFileName(relParts[^1], "file.bin", string.Empty, false);
                                var targetDir = relParts.Length > 1
                                    ? Path.Combine([folderPath, .. relParts[..^1]])
                                    : folderPath;
                                Directory.CreateDirectory(targetDir);
                                var fileBytes = string.IsNullOrEmpty(uf.ContentBase64)
                                    ? []
                                    : Convert.FromBase64String(uf.ContentBase64);
                                await File.WriteAllBytesAsync(Path.Combine(targetDir, safeLeaf), fileBytes, ct);
                                writtenCount++;
                            }
                        }
                        Log($"FileDialog {dialogId[..8]} folder accepted => '{folderPath}' ({writtenCount} files)");
                        return new DcaFileDialogResult(true, folderPath, Path.GetFileName(folderPath));
                    }

                    var fallbackName = string.IsNullOrWhiteSpace(suggestedName)
                        ? (string.IsNullOrEmpty(ext) ? "import.bin" : $"import.{ext}")
                        : suggestedName;
                    var safeName = SanitizeFileName(response.FileName, fallbackName, ext, req.AddExtension);
                    var tempPath = Path.Combine(sessionTempDir, $"{Guid.NewGuid():N}_{safeName}");

                    if (string.Equals(req.Mode, "open", StringComparison.Ordinal))
                    {
                        var bytes = string.IsNullOrEmpty(response.ContentBase64)
                            ? []
                            : Convert.FromBase64String(response.ContentBase64);
                        await File.WriteAllBytesAsync(tempPath, bytes, ct);
                        Log($"FileDialog {dialogId[..8]} open accepted => '{safeName}' ({bytes.Length} bytes)");
                    }
                    else
                    {
                        Log($"FileDialog {dialogId[..8]} save accepted => '{safeName}'");
                    }

                    return new DcaFileDialogResult(true, tempPath, safeName);
                }
                catch (OperationCanceledException)
                {
                    return new DcaFileDialogResult(false, null, null);
                }
                catch (Exception ex)
                {
                    Log($"FileDialog {dialogId[..8]} failed: {ex.Message}");
                    await sendToast($"File dialog failed: {ex.Message}", "error");
                    return new DcaFileDialogResult(false, null, null);
                }
                finally
                {
                    pendingFileDialogs.TryRemove(dialogId, out _);
                    _ = SendJsonAsync(new { type = "file_dialog_close", dialog_id = dialogId }, CancellationToken.None);
                }
            };
            Action<string, string> onFileSaveAccepted = (tempPath, downloadFileName) =>
            {
                _ = Task.Run(async () =>
                {
                    try
                    {
                        var deadline = DateTime.UtcNow.AddSeconds(60);
                        long? lastSize = null;
                        byte[]? exportedBytes = null;

                        while (DateTime.UtcNow < deadline && !ct.IsCancellationRequested)
                        {
                            if (!File.Exists(tempPath))
                            {
                                await Task.Delay(100, ct);
                                continue;
                            }

                            var len = new FileInfo(tempPath).Length;
                            if (lastSize != len)
                            {
                                lastSize = len;
                                await Task.Delay(150, ct);
                                continue;
                            }

                            try
                            {
                                await using var fs = new FileStream(tempPath, FileMode.Open, FileAccess.Read, FileShare.None);
                                using var ms = new MemoryStream();
                                await fs.CopyToAsync(ms, ct);
                                exportedBytes = ms.ToArray();
                                break;
                            }
                            catch (IOException)
                            {
                                await Task.Delay(100, ct);
                            }
                        }

                        if (exportedBytes is null)
                        {
                            Log($"Export watcher timed out waiting for '{downloadFileName}'");
                            return;
                        }

                        await SendJsonAsync(new
                        {
                            type = "file_download",
                            filename = downloadFileName,
                            content_base64 = Convert.ToBase64String(exportedBytes),
                            mime_type = "application/octet-stream",
                        }, ct);
                        Log($"Exported '{downloadFileName}' ({exportedBytes.Length} bytes) -> browser download");
                        await sendToast($"Exported '{downloadFileName}' ({exportedBytes.Length} bytes).", "info");
                    }
                    catch (OperationCanceledException)
                    {
                    }
                    catch (Exception ex)
                    {
                        Log($"Export download failed for '{downloadFileName}': {ex.Message}");
                        await sendToast($"Export failed: {ex.Message}", "error");
                    }
                    finally
                    {
                        try
                        {
                            if (File.Exists(tempPath)) File.Delete(tempPath);
                        }
                        catch
                        {
                        }
                    }
                }, CancellationToken.None);
            };

            var ctx = new DcaDeviceContext(_sessionInfo.DeviceId, _sessionInfo.AppId, _api, notifyBinaryChanged);

            try
            {
                var deviceRecord = await _api.GetDeviceAsync(_sessionInfo.DeviceId, ct);
                if (deviceRecord is not null)
                {
                    ctx.ProjectId = deviceRecord.ProjectId;
                    if (!string.IsNullOrWhiteSpace(deviceRecord.IndividualAddress))
                    {
                        ctx.IndividualAddress = deviceRecord.IndividualAddress;
                    }
                    if (!string.IsNullOrWhiteSpace(deviceRecord.Name))
                    {
                        ctx.DeviceName = deviceRecord.Name;
                    }
                    if (!string.IsNullOrWhiteSpace(deviceRecord.ApplicationProgramId))
                    {
                        ctx.ApplicationProgramId = deviceRecord.ApplicationProgramId;
                    }

                    if (deviceRecord.ProjectId is { } pid)
                    {
                        try
                        {
                            var gas = await _api.ListGroupAddressesAsync(pid, ct);
                            foreach (var ga in gas)
                            {
                                ctx.InitialGroupAddresses.Add(new DcaGroupAddressMetadata(
                                    ga.Id,
                                    ga.Address,
                                    ga.Name,
                                    ga.DatapointType ?? string.Empty,
                                    ga.Description ?? string.Empty));
                            }
                        }
                        catch
                        {
                            // Ignore GA lookup failure on offline/mock endpoints
                        }
                    }

                    try
                    {
                        var links = await _api.ListDeviceLinksAsync(_sessionInfo.DeviceId, ct);
                        foreach (var lk in links)
                        {
                            ctx.InitialLinks.Add(new DcaLinkMetadata(
                                lk.ComObjectRefId,
                                lk.GroupAddressId,
                                lk.GroupAddress,
                                lk.IsSending));
                        }
                    }
                    catch
                    {
                        // Ignore link lookup failure on offline/mock endpoints
                    }
                }
            }
            catch
            {
                // Ignore device lookup failure so DCA session can still attach
            }

            try
            {
                var schemaJson = await _api.GetDeviceSchemaJsonAsync(_sessionInfo.DeviceId, ct);
                if (!string.IsNullOrWhiteSpace(schemaJson))
                {
                    using var doc = JsonDocument.Parse(schemaJson);
                    if (doc.RootElement.TryGetProperty("channels", out var channelsEl) &&
                        channelsEl.ValueKind == JsonValueKind.Array)
                    {
                        foreach (var ch in channelsEl.EnumerateArray())
                        {
                            if (!ch.TryGetProperty("blocks", out var blocksEl) ||
                                blocksEl.ValueKind != JsonValueKind.Array) continue;
                            foreach (var blk in blocksEl.EnumerateArray())
                            {
                                if (!blk.TryGetProperty("parameters", out var paramsEl) ||
                                    paramsEl.ValueKind != JsonValueKind.Array) continue;
                                foreach (var param in paramsEl.EnumerateArray())
                                {
                                    if (param.TryGetProperty("param_ref_id", out var refProp) &&
                                        param.TryGetProperty("value", out var valProp) &&
                                        refProp.GetString() is { Length: > 0 } refId)
                                    {
                                        var strVal = valProp.ValueKind == JsonValueKind.String
                                            ? valProp.GetString() ?? string.Empty
                                            : valProp.GetRawText();
                                        ctx.InitialParameters[refId] = strVal;

                                        var text = param.TryGetProperty("text", out var txtProp) && txtProp.ValueKind == JsonValueKind.String
                                            ? txtProp.GetString() ?? refId
                                            : refId;
                                        var defaultVal = param.TryGetProperty("default_value", out var defProp) && defProp.ValueKind != JsonValueKind.Null
                                            ? (defProp.ValueKind == JsonValueKind.String ? defProp.GetString() ?? strVal : defProp.GetRawText())
                                            : strVal;
                                        var access = param.TryGetProperty("access", out var accProp) && accProp.ValueKind == JsonValueKind.String
                                            ? accProp.GetString() ?? "ReadWrite"
                                            : "ReadWrite";
                                        long? minInc = null;
                                        long? maxInc = null;
                                        var options = new List<(string Value, string Text)>();
                                        if (param.TryGetProperty("kind", out var kindProp) && kindProp.ValueKind == JsonValueKind.Object)
                                        {
                                            if (kindProp.TryGetProperty("Number", out var numProp) && numProp.ValueKind == JsonValueKind.Object)
                                            {
                                                if (numProp.TryGetProperty("min_inclusive", out var minP) && minP.ValueKind == JsonValueKind.Number && minP.TryGetInt64(out var mn)) minInc = mn;
                                                if (numProp.TryGetProperty("max_inclusive", out var maxP) && maxP.ValueKind == JsonValueKind.Number && maxP.TryGetInt64(out var mx)) maxInc = mx;
                                            }
                                            if (kindProp.TryGetProperty("Restriction", out var restProp) &&
                                                restProp.ValueKind == JsonValueKind.Object &&
                                                restProp.TryGetProperty("enumerations", out var enumsProp) &&
                                                enumsProp.ValueKind == JsonValueKind.Array)
                                            {
                                                foreach (var en in enumsProp.EnumerateArray())
                                                {
                                                    var ev = en.TryGetProperty("value", out var vp)
                                                        ? (vp.ValueKind == JsonValueKind.String ? vp.GetString() ?? string.Empty : vp.GetRawText())
                                                        : string.Empty;
                                                    var et = en.TryGetProperty("text", out var tp) && tp.ValueKind == JsonValueKind.String
                                                        ? tp.GetString() ?? ev
                                                        : ev;
                                                    options.Add((ev, et));
                                                }
                                            }
                                        }
                                        uint? offsetVal = param.TryGetProperty("offset", out var offP) && offP.ValueKind == JsonValueKind.Number && offP.TryGetUInt32(out var offU)
                                            ? offU
                                            : null;
                                        byte? bitOffsetVal = param.TryGetProperty("bit_offset", out var boP) && boP.ValueKind == JsonValueKind.Number && boP.TryGetByte(out var boB)
                                            ? boB
                                            : null;
                                        ctx.InitialParameterMetadata[refId] = new DcaParameterMetadata(
                                            refId,
                                            text,
                                            strVal,
                                            defaultVal,
                                            access,
                                            minInc,
                                            maxInc,
                                            options,
                                            offsetVal,
                                            bitOffsetVal);
                                    }
                                }
                            }
                        }
                    }

                    if (doc.RootElement.TryGetProperty("active_com_objects", out var comObjsEl) &&
                        comObjsEl.ValueKind == JsonValueKind.Array)
                    {
                        foreach (var co in comObjsEl.EnumerateArray())
                        {
                            var coRefId = co.TryGetProperty("com_object_ref_id", out var crp) ? crp.GetString() ?? string.Empty : string.Empty;
                            if (string.IsNullOrWhiteSpace(coRefId)) continue;
                            uint num = co.TryGetProperty("number", out var np) && np.TryGetUInt32(out var n) ? n : 0;
                            var name = co.TryGetProperty("name", out var nmp) ? nmp.GetString() ?? coRefId : coRefId;
                            var text = co.TryGetProperty("text", out var tp) ? tp.GetString() ?? name : name;
                            var fnText = co.TryGetProperty("function_text", out var fp) && fp.ValueKind == JsonValueKind.String ? fp.GetString() ?? string.Empty : string.Empty;
                            var objSize = co.TryGetProperty("object_size", out var osp) && osp.ValueKind == JsonValueKind.String ? osp.GetString() ?? string.Empty : string.Empty;
                            var dpt = co.TryGetProperty("datapoint_type", out var dptp) && dptp.ValueKind == JsonValueKind.String ? dptp.GetString() ?? string.Empty : string.Empty;
                            ctx.InitialComObjects.Add(new DcaComObjectMetadata(coRefId, num, name, text, fnText, objSize, dpt));
                        }
                    }
                }
            }
            catch
            {
                // Ignore schema lookup failure on unconfigured/offline devices
            }

            if (deviceInfo is not null)
            {
                foreach (var b in deviceInfo.BinaryData)
                {
                    try
                    {
                        var blob = await _api.GetBinaryDataAsync(_sessionInfo.DeviceId, b.Name, ct);
                        if (blob is not null)
                        {
                            ctx.InitialBinaryData[b.Name] = blob;
                        }
                    }
                    catch
                    {
                        // Ignore unreadable individual blob
                    }
                }
            }

            Log($"Device state loaded (PA={ctx.IndividualAddress}, name='{ctx.DeviceName}', app='{ctx.ApplicationProgramId ?? reportAppFallback(deviceInfo, _sessionInfo)}', params={ctx.InitialParameters.Count}, blobs={ctx.InitialBinaryData.Count})");

            using var report = DcaPackageLoader.LoadAndInspect(archiveBytes, ctx);
            Log($"Activated plugin (liveView={report.LiveRootView?.GetType().FullName ?? "none"}, liveVM={report.LiveViewModel?.GetType().FullName ?? "none"}, bamlViews={report.HydratedBamlViews.Count}, missingDeps={report.MissingDependencies.Count})");

            DcaWorkspaceModel? initialWorkspaceModel = null;
            try
            {
                byte[]? savedBlob = ctx.InitialBinaryData.TryGetValue(DcaViewModelBinder.WorkspaceBlobName, out var cachedBlob)
                    ? cachedBlob
                    : await ctx.ReadBinaryDataAsync(DcaViewModelBinder.WorkspaceBlobName, ct);
                if (savedBlob is { Length: > 0 })
                {
                    initialWorkspaceModel = DcaWorkspaceModel.FromJson(savedBlob);
                }
            }
            catch
            {
                // Ignore missing or unreadable saved workspace state on attach
            }

            var ui = BuildSessionUi(
                report,
                deviceInfo,
                ctx,
                async () =>
                {
                    if (sendTreeCallback is not null) await sendTreeCallback();
                },
                initialWorkspaceModel,
                sendToast,
                Log,
                showDialogAsync,
                onModalWindowOpen,
                onModalWindowClose,
                showFileDialogAsync,
                onFileSaveAccepted);
            uiRef = ui;

            sendTreeCallback = async () =>
            {
                if (ws.State == WebSocketState.Open)
                {
                    await SendRawAsync(ui.SerializeUiTreeMessage(), ct);
                }
            };

            if (report.SyncContext is { } activeSyncCtx)
            {
                var pendingTreePush = 0;
                activeSyncCtx.OnCallbackCompleted += () =>
                {
                    if (Interlocked.Exchange(ref pendingTreePush, 1) != 0) return;
                    _ = Task.Run(async () =>
                    {
                        try
                        {
                            await Task.Delay(50, ct);
                            Interlocked.Exchange(ref pendingTreePush, 0);
                            if (sendTreeCallback is not null) await sendTreeCallback();
                        }
                        catch
                        {
                            Interlocked.Exchange(ref pendingTreePush, 0);
                        }
                    }, ct);
                };
            }

            await sendTreeCallback();
            Log("Initial UI tree pushed");

            var eventChannel = Channel.CreateUnbounded<string>(new UnboundedChannelOptions { SingleReader = true });
            var eventWorker = Task.Run(async () =>
            {
                await foreach (var rawEvent in eventChannel.Reader.ReadAllAsync(ct))
                {
                    var evtDesc = DescribeIncomingEvent(ui.Root, rawEvent);
                    try
                    {
                        var handled = await ui.DispatchBrowserEventAsync(rawEvent, ct);
                        Log($"{evtDesc} -> handled={handled}");
                        if (handled)
                        {
                            await sendTreeCallback();
                        }
                    }
                    catch (OperationCanceledException) when (ct.IsCancellationRequested)
                    {
                        break;
                    }
                    catch (Exception ex)
                    {
                        Log($"{evtDesc} failed: {ex.Message}");
                        await sendToast($"Action failed: {ex.Message}", "error");
                    }
                }
            }, ct);

            var buffer = new byte[64 * 1024];
            try
            {
                while (ws.State == WebSocketState.Open && !ct.IsCancellationRequested)
                {
                    using var msgStream = new MemoryStream();
                    WebSocketReceiveResult res;
                    do
                    {
                        res = await ws.ReceiveAsync(new ArraySegment<byte>(buffer), ct);
                        if (res.MessageType == WebSocketMessageType.Close)
                        {
                            return;
                        }
                        msgStream.Write(buffer, 0, res.Count);
                    }
                    while (!res.EndOfMessage);

                    if (res.MessageType != WebSocketMessageType.Text) continue;

                    var rawText = Encoding.UTF8.GetString(msgStream.ToArray());
                    if (TryHandleControlFrame(rawText, pendingDialogs, pendingFileDialogs, openModalCloseActions, Log))
                    {
                        continue;
                    }
                    if (IsResyncRequest(rawText))
                    {
                        Log("Browser requested resync -> pushing UI tree");
                        await sendTreeCallback();
                        continue;
                    }

                    eventChannel.Writer.TryWrite(rawText);
                }
            }
            finally
            {
                eventChannel.Writer.TryComplete();
                foreach (var tcs in pendingDialogs.Values)
                {
                    tcs.TrySetCanceled();
                }
                foreach (var tcs in pendingFileDialogs.Values)
                {
                    tcs.TrySetCanceled();
                }
                foreach (var closeAct in openModalCloseActions.Values)
                {
                    try { closeAct(); } catch { }
                }
                try { await eventWorker; } catch { }
            }
        }
        finally
        {
            try
            {
                if (Directory.Exists(sessionTempDir))
                {
                    Directory.Delete(sessionTempDir, recursive: true);
                }
            }
            catch
            {
            }
            Log("Session closed");
        }
    }

    private static string reportAppFallback(DeviceDcaInfoDto? deviceInfo, DcaSessionInfoDto session)
        => deviceInfo?.ApplicationProgramId ?? session.AppId;

    private static string DescribeIncomingEvent(UiControl root, string rawJson)
    {
        try
        {
            using var doc = JsonDocument.Parse(rawJson);
            var rootEl = doc.RootElement;
            var evtName = rootEl.TryGetProperty("event", out var evProp) ? evProp.GetString() ?? "?" : "?";
            var nodeId = rootEl.TryGetProperty("node_id", out var nidProp) ? nidProp.GetString() ?? "?" : "?";
            var valSuffix = rootEl.TryGetProperty("value", out var valProp) &&
                            valProp.ValueKind != JsonValueKind.Null
                ? $" value={valProp.GetRawText()}"
                : string.Empty;
            var target = FindNodeById(root, nodeId);
            var ctrlDesc = FormatControlSummary(target);
            return $"Event '{evtName}' on {nodeId} ({ctrlDesc}){valSuffix}";
        }
        catch (JsonException)
        {
            return $"Event <invalid json: {rawJson.Length} chars>";
        }
    }

    private static UiControl? FindNodeById(UiControl root, string nodeId)
    {
        var stack = new Stack<UiControl>();
        stack.Push(root);
        while (stack.Count > 0)
        {
            var cur = stack.Pop();
            if (string.Equals(cur.Id, nodeId, StringComparison.Ordinal)) return cur;
            for (var i = cur.Children.Count - 1; i >= 0; i--)
            {
                stack.Push(cur.Children[i]);
            }
        }
        return null;
    }

    private static string FormatControlSummary(UiControl? ctrl)
    {
        if (ctrl is null) return "unknown control";
        var parts = new List<string> { ctrl.GetType().Name };
        if (!string.IsNullOrWhiteSpace(ctrl.ControlName)) parts.Add($"name='{ctrl.ControlName}'");
        if (!string.IsNullOrWhiteSpace(ctrl.Text)) parts.Add($"text='{ctrl.Text}'");
        return string.Join(' ', parts);
    }

    private sealed record FileDialogUploadFile(string FileName, string ContentBase64);

    private sealed record FileDialogClientResponse(
        bool Accepted,
        string? FileName,
        string? ContentBase64,
        List<FileDialogUploadFile>? Files = null);

    private static string ResolveDefaultExtension(string? defaultExt, string? filter)
    {
        var ext = (defaultExt ?? string.Empty).Trim().TrimStart('.');
        if (!string.IsNullOrEmpty(ext)) return ext;

        if (string.IsNullOrWhiteSpace(filter)) return string.Empty;
        var parts = filter.Split('|');
        for (var i = 1; i < parts.Length; i += 2)
        {
            foreach (var token in parts[i].Split(';', StringSplitOptions.RemoveEmptyEntries | StringSplitOptions.TrimEntries))
            {
                if (token.StartsWith("*.", StringComparison.Ordinal))
                {
                    var candidate = token[2..].Trim();
                    if (!string.IsNullOrEmpty(candidate) && !candidate.Contains('*', StringComparison.Ordinal))
                    {
                        return candidate;
                    }
                }
            }
        }
        return string.Empty;
    }

    private static string SanitizeFileName(string? rawName, string fallbackName, string defaultExt, bool addExtension)
    {
        var nameOnly = Path.GetFileName((rawName ?? string.Empty).Trim());
        var invalid = Path.GetInvalidFileNameChars();
        if (!string.IsNullOrEmpty(nameOnly))
        {
            nameOnly = string.Concat(nameOnly.Select(c => Array.IndexOf(invalid, c) >= 0 ? '_' : c)).Trim();
        }
        if (string.IsNullOrWhiteSpace(nameOnly) || nameOnly is "." or "..")
        {
            nameOnly = Path.GetFileName(fallbackName);
        }
        if (string.IsNullOrWhiteSpace(nameOnly))
        {
            nameOnly = string.IsNullOrEmpty(defaultExt) ? "file.bin" : $"file.{defaultExt}";
        }
        if (addExtension && !string.IsNullOrEmpty(defaultExt) && !Path.HasExtension(nameOnly))
        {
            nameOnly = $"{nameOnly}.{defaultExt}";
        }
        return nameOnly;
    }

    private static bool TryHandleControlFrame(
        string rawJson,
        ConcurrentDictionary<string, TaskCompletionSource<string>> pendingDialogs,
        ConcurrentDictionary<string, TaskCompletionSource<FileDialogClientResponse>> pendingFileDialogs,
        ConcurrentDictionary<string, Action> openModalCloseActions,
        Action<string> log)
    {
        try
        {
            using var doc = JsonDocument.Parse(rawJson);
            var rootEl = doc.RootElement;
            if (!rootEl.TryGetProperty("type", out var typeProp)) return false;
            var msgType = typeProp.GetString();

            if (string.Equals(msgType, "dialog_response", StringComparison.Ordinal))
            {
                var dialogId = rootEl.TryGetProperty("dialog_id", out var idEl) ? idEl.GetString() : null;
                var result = rootEl.TryGetProperty("result", out var resEl) ? resEl.GetString() ?? "OK" : "OK";
                if (!string.IsNullOrEmpty(dialogId) && pendingDialogs.TryGetValue(dialogId, out var tcs))
                {
                    tcs.TrySetResult(result);
                }
                return true;
            }

            if (string.Equals(msgType, "file_dialog_response", StringComparison.Ordinal))
            {
                var dialogId = rootEl.TryGetProperty("dialog_id", out var idEl) ? idEl.GetString() : null;
                var result = rootEl.TryGetProperty("result", out var resEl) ? resEl.GetString() : null;
                var accepted = string.Equals(result, "ok", StringComparison.OrdinalIgnoreCase);
                var fileName = rootEl.TryGetProperty("filename", out var fnEl) ? fnEl.GetString() : null;
                var contentBase64 = rootEl.TryGetProperty("content_base64", out var b64El) ? b64El.GetString() : null;
                List<FileDialogUploadFile>? files = null;
                if (rootEl.TryGetProperty("files", out var filesEl) && filesEl.ValueKind == JsonValueKind.Array)
                {
                    files = [];
                    foreach (var entry in filesEl.EnumerateArray())
                    {
                        var entryName = entry.TryGetProperty("filename", out var efn) ? efn.GetString() : null;
                        var entryData = entry.TryGetProperty("content_base64", out var eb64) ? eb64.GetString() : null;
                        if (!string.IsNullOrWhiteSpace(entryName) && entryData is not null)
                        {
                            files.Add(new FileDialogUploadFile(entryName, entryData));
                        }
                    }
                }
                if (!string.IsNullOrEmpty(dialogId) && pendingFileDialogs.TryGetValue(dialogId, out var tcs))
                {
                    tcs.TrySetResult(new FileDialogClientResponse(accepted, fileName, contentBase64, files));
                }
                return true;
            }

            if (string.Equals(msgType, "modal_window_action", StringComparison.Ordinal))
            {
                var windowId = rootEl.TryGetProperty("window_id", out var idEl) ? idEl.GetString() : null;
                var action = rootEl.TryGetProperty("action", out var actEl) ? actEl.GetString() : null;
                log($"ModalWindow action='{action}' on {windowId}");
                if (!string.IsNullOrEmpty(windowId) &&
                    openModalCloseActions.TryGetValue(windowId, out var closeAction))
                {
                    closeAction();
                }
                return true;
            }

            return false;
        }
        catch (JsonException)
        {
            return false;
        }
    }

    private static bool IsResyncRequest(string rawJson)
    {
        try
        {
            using var doc = JsonDocument.Parse(rawJson);
            return doc.RootElement.TryGetProperty("type", out var typeProp) &&
                   string.Equals(typeProp.GetString(), "resync", StringComparison.Ordinal);
        }
        catch (JsonException)
        {
            return false;
        }
    }

    internal static VirtualUiSession BuildSessionUi(
        DcaInspectionReport report,
        DeviceDcaInfoDto? deviceInfo,
        DcaDeviceContext ctx,
        Func<Task> pushUiUpdate,
        DcaWorkspaceModel? initialWorkspaceModel = null,
        Func<string, string, Task>? sendToast = null,
        Action<string>? log = null,
        Func<string, string, string[], string, Task<string>>? showDialogAsync = null,
        Action<string, string, UiControl?, Action>? onModalWindowOpen = null,
        Action<string>? onModalWindowClose = null,
        Func<DcaFileDialogRequest, Task<DcaFileDialogResult>>? showFileDialogAsync = null,
        Action<string, string>? onFileSaveAccepted = null)
    {
        var tabs = new UiTabs();

        // Tab 1: Hydrated / native DCA view (or fallback summary if unavailable)
        var overviewTab = new UiPanel { Text = "DCA View" };
        if (report.LoadedRootControl is not null)
        {
            LiveViewModelBridge? vmBridge = null;
            if (report.LiveViewModel is not null)
            {
                vmBridge = new LiveViewModelBridge(
                    report.LoadedRootControl,
                    report.LiveViewModel,
                    pushUiUpdate,
                    sendToast);
                log?.Invoke($"LiveViewModelBridge bound {vmBridge.BoundControlCount} control(s), {vmBridge.BoundCommandCount} command(s)");
            }
            var refreshFromLive = DcaViewModelBinder.Bind(
                report.LoadedRootControl,
                report,
                deviceInfo,
                ctx,
                initialWorkspaceModel,
                sendToast,
                vmBridge?.BoundControls,
                pushUiUpdate);
            if (report.LiveRootView is not null)
            {
                _ = LiveWpfEventBridge.Attach(
                    report.LiveRootView,
                    report.LoadedRootControl,
                    sendToast,
                    pushUiUpdate,
                    log,
                    showDialogAsync,
                    onModalWindowOpen,
                    onModalWindowClose,
                    refreshFromLive,
                    showFileDialogAsync,
                    onFileSaveAccepted);
            }
            overviewTab.Children.Add(report.LoadedRootControl);
        }
        else
        {
            overviewTab.Children.Add(BuildDiagnosticSummaryGroup(report, deviceInfo));
        }
        tabs.Children.Add(overviewTab);

        // Tab 2: Binary Data manager backed by wkx.db
        var binTab = new UiPanel { Text = "Binary Data" };
        var binGrid = new UiDataGrid();
        binGrid.Columns.AddRange(["Name", "Size (Bytes)", "Updated"]);
        if (deviceInfo is not null)
        {
            foreach (var b in deviceInfo.BinaryData)
            {
                binGrid.Rows.Add([b.Name, b.Size.ToString(), b.UpdatedAt]);
            }
        }

        var blobNameInput = new UiTextBox { Text = "Blob Name", Value = "DaliConfig" };
        var blobDataInput = new UiTextBox { Text = "Payload (UTF-8 or hex:010203)", Value = "hex:01020304" };
        var binStatus = new UiLabel { Text = "Ready." };
        var saveBlobBtn = new UiButton
        {
            Text = "Save Binary Blob to DB",
            OnClick = async () =>
            {
                try
                {
                    var name = blobNameInput.Value.Trim();
                    if (string.IsNullOrEmpty(name))
                    {
                        binStatus.Text = "Blob name cannot be empty.";
                        return;
                    }
                    byte[] payloadBytes = blobDataInput.Value.StartsWith("hex:", StringComparison.OrdinalIgnoreCase)
                        ? Convert.FromHexString(blobDataInput.Value[4..].Replace(" ", ""))
                        : Encoding.UTF8.GetBytes(blobDataInput.Value);
                    await ctx.WriteBinaryDataAsync(name, payloadBytes);

                    var refreshed = await ctx.Api.GetDeviceDcaInfoAsync(ctx.DeviceId);
                    binGrid.Rows.Clear();
                    if (refreshed is not null)
                    {
                        foreach (var b in refreshed.BinaryData)
                        {
                            binGrid.Rows.Add([b.Name, b.Size.ToString(), b.UpdatedAt]);
                        }
                    }
                    binStatus.Text = $"Saved '{name}' ({payloadBytes.Length} bytes) to wkx.db.";
                }
                catch (Exception ex)
                {
                    binStatus.Text = $"Error: {ex.Message}";
                }
            },
        };

        var binGroup = new UiGroup { Text = "Store Binary Blob" };
        binGroup.Children.Add(blobNameInput);
        binGroup.Children.Add(blobDataInput);
        binGroup.Children.Add(saveBlobBtn);
        binGroup.Children.Add(binStatus);

        binTab.Children.Add(binGrid);
        binTab.Children.Add(binGroup);
        tabs.Children.Add(binTab);

        // Tab 3: Live KNX Bus Probe (Falcon Bridge)
        var knxTab = new UiPanel { Text = "KNX Bus Probe" };
        var objInput = new UiTextBox { Text = "Object Index (0=Device, 1=Addr, 2=Assoc, 3=App)", Value = "0" };
        var pidInput = new UiTextBox { Text = "Property ID (11=Serial, 12=Manufacturer, 13=ProgramVersion)", Value = "12" };
        var knxResult = new UiLabel { Text = "Click Read Property to test live Falcon proxy -> wkx-knx." };
        var readPropBtn = new UiButton
        {
            Text = "Read Property from Device",
            OnClick = async () =>
            {
                try
                {
                    if (!byte.TryParse(objInput.Value.Trim(), out var objIdx) ||
                        !byte.TryParse(pidInput.Value.Trim(), out var pid))
                    {
                        knxResult.Text = "Object Index and Property ID must be integers (0..255).";
                        return;
                    }
                    var resp = await ctx.Bus.ReadPropertyAsync(objIdx, pid);
                    knxResult.Text = $"Mask {resp.MaskVersion} | Obj {objIdx} PID {pid} => 0x{resp.DataHex}";
                }
                catch (Exception ex)
                {
                    knxResult.Text = $"KNX Read failed: {ex.Message}";
                }
            },
        };

        var knxGroup = new UiGroup { Text = "Falcon KNX Property Read (Mask-Verified)" };
        knxGroup.Children.Add(objInput);
        knxGroup.Children.Add(pidInput);
        knxGroup.Children.Add(readPropBtn);
        knxGroup.Children.Add(knxResult);
        knxTab.Children.Add(knxGroup);
        tabs.Children.Add(knxTab);

        // Tab 4: Host / Assembly & BAML diagnostics
        var hostTab = new UiPanel { Text = "Host Info" };
        hostTab.Children.Add(BuildDiagnosticSummaryGroup(report, deviceInfo));
        tabs.Children.Add(hostTab);

        _ = pushUiUpdate;
        return new VirtualUiSession(tabs);
    }

    private static UiGroup BuildDiagnosticSummaryGroup(DcaInspectionReport report, DeviceDcaInfoDto? deviceInfo)
    {
        var summaryGroup = new UiGroup { Text = $"{report.DisplayName} ({report.AppId})" };
        summaryGroup.Children.Add(new UiLabel
        {
            Text = $"Assembly: {report.AssemblyName} | 64-bit: {(report.Is64BitCompatible ? "Yes" : "No")} | Target Program: {deviceInfo?.ApplicationProgramId ?? "—"}",
        });
        summaryGroup.Children.Add(new UiLabel
        {
            Text = report.HydratedBamlViews.Count > 0
                ? $"Status: Loaded cleanly with {report.HydratedBamlViews.Count} hydrated BAML view(s)."
                : report.MissingDependencies.Count == 0
                    ? "Status: Assembly loaded cleanly into collectible AssemblyLoadContext."
                    : $"Missing ETS/Win32 host shim dependencies ({report.MissingDependencies.Count}):",
        });
        if (report.MissingDependencies.Count > 0)
        {
            var depsGrid = new UiDataGrid();
            depsGrid.Columns.Add("Missing Host Dependency / Exception");
            foreach (var dep in report.MissingDependencies)
            {
                depsGrid.Rows.Add([dep]);
            }
            summaryGroup.Children.Add(depsGrid);
        }
        if (report.DiscoveredUiTypes.Count > 0)
        {
            var typesGrid = new UiDataGrid();
            typesGrid.Columns.Add($"Discovered Types ({report.DiscoveredUiTypes.Count})");
            foreach (var t in report.DiscoveredUiTypes)
            {
                typesGrid.Rows.Add([t]);
            }
            summaryGroup.Children.Add(typesGrid);
        }
        if (!string.IsNullOrEmpty(report.LoadError))
        {
            summaryGroup.Children.Add(new UiLabel { Text = $"Load Error: {report.LoadError}" });
        }
        return summaryGroup;
    }

    private static Task SendTextAsync(ClientWebSocket ws, string text, CancellationToken ct)
    {
        var bytes = Encoding.UTF8.GetBytes(text);
        return ws.SendAsync(new ArraySegment<byte>(bytes), WebSocketMessageType.Text, endOfMessage: true, ct);
    }
}
