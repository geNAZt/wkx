using System.Collections.Concurrent;
using System.IO.Compression;
using System.Net;
using System.Net.Sockets;
using System.Text;
using System.Text.Json;
using Wkx.EtsShim;
using Wkx.UiShim;

namespace Wkx.DcaHost;

internal static class Program
{
    public static async Task<int> Main(string[] args)
    {
        var serverUrl = "http://127.0.0.1:8080";
        var hasExplicitServer = false;
        string? singleSessionId = null;
        string? inspectPath = null;
        string? verifyUiPath = null;
        string? probeRuntimePath = null;
        string? exerciseUiPath = null;
        string? discoverFlowsPath = null;
        string? runFlowsPath = null;
        string? flowsFilePath = null;
        string? outPath = null;
        var exerciseDeviceId = "exercise-dev";
        var strict = false;
        var selfTest = false;

        for (var i = 0; i < args.Length; i++)
        {
            switch (args[i])
            {
                case "--self-test":
                    selfTest = true;
                    break;
                case "--strict":
                    strict = true;
                    break;
                case "--inspect" when i + 1 < args.Length:
                    inspectPath = args[++i];
                    break;
                case "--verify-ui" when i + 1 < args.Length:
                    verifyUiPath = args[++i];
                    break;
                case "--probe-runtime" when i + 1 < args.Length:
                    probeRuntimePath = args[++i];
                    break;
                case "--exercise-ui" when i + 1 < args.Length:
                    exerciseUiPath = args[++i];
                    break;
                case "--discover-flows" when i + 1 < args.Length:
                    discoverFlowsPath = args[++i];
                    break;
                case "--run-flows" when i + 1 < args.Length:
                    runFlowsPath = args[++i];
                    break;
                case "--flows" when i + 1 < args.Length:
                    flowsFilePath = args[++i];
                    break;
                case "--out" when i + 1 < args.Length:
                    outPath = args[++i];
                    break;
                case "--device" when i + 1 < args.Length:
                    exerciseDeviceId = args[++i];
                    break;
                case "--server" when i + 1 < args.Length:
                    serverUrl = args[++i];
                    hasExplicitServer = true;
                    break;
                case "--session" when i + 1 < args.Length:
                    singleSessionId = args[++i];
                    break;
            }
        }

        if (!string.IsNullOrWhiteSpace(inspectPath))
        {
            return await RunInspectAsync(inspectPath, strict);
        }

        if (!string.IsNullOrWhiteSpace(verifyUiPath))
        {
            return await RunVerifyUiAsync(verifyUiPath);
        }

        if (!string.IsNullOrWhiteSpace(probeRuntimePath))
        {
            return await RunProbeRuntimeAsync(probeRuntimePath);
        }

        if (!string.IsNullOrWhiteSpace(discoverFlowsPath))
        {
            return await DcaFlowRunner.DiscoverFlowsAsync(
                discoverFlowsPath,
                outPath,
                hasExplicitServer ? serverUrl : null,
                exerciseDeviceId);
        }

        if (!string.IsNullOrWhiteSpace(runFlowsPath))
        {
            return await DcaFlowRunner.RunFlowsAsync(
                runFlowsPath,
                flowsFilePath ?? string.Empty,
                hasExplicitServer ? serverUrl : null,
                exerciseDeviceId);
        }

        if (!string.IsNullOrWhiteSpace(exerciseUiPath))
        {
            return await RunExerciseUiAsync(
                exerciseUiPath,
                hasExplicitServer ? serverUrl : null,
                exerciseDeviceId);
        }

        if (selfTest)
        {
            return await RunSelfTestAsync();
        }

        using var cts = new CancellationTokenSource();
        Console.CancelKeyPress += (_, e) =>
        {
            e.Cancel = true;
            cts.Cancel();
        };

        using var api = new WkxApiClient(serverUrl);
        Console.WriteLine($"[dca-host] Watching {serverUrl} for active DCA sessions...");

        if (!string.IsNullOrWhiteSpace(singleSessionId))
        {
            var sessions = await api.ListDcaSessionsAsync(cts.Token);
            var target = sessions.FirstOrDefault(s => s.SessionId == singleSessionId);
            if (target is null)
            {
                await Console.Error.WriteLineAsync($"[dca-host] Session '{singleSessionId}' not found on {serverUrl}.");
                return 1;
            }
            var runner = new SessionRunner(api, target);
            await runner.RunAsync(cts.Token);
            return 0;
        }

        var activeTasks = new ConcurrentDictionary<string, Task>();
        while (!cts.IsCancellationRequested)
        {
            try
            {
                var sessions = await api.ListDcaSessionsAsync(cts.Token);
                foreach (var s in sessions)
                {
                    if (s.HostConnected || activeTasks.ContainsKey(s.SessionId))
                    {
                        continue;
                    }

                    var task = Task.Run(async () =>
                    {
                        try
                        {
                            var runner = new SessionRunner(api, s);
                            await runner.RunAsync(cts.Token);
                        }
                        catch (OperationCanceledException)
                        {
                            // Normal shutdown
                        }
                        catch (Exception ex)
                        {
                            await Console.Error.WriteLineAsync($"[dca-host] Session {s.SessionId} ended with error: {ex.Message}");
                        }
                        finally
                        {
                            activeTasks.TryRemove(s.SessionId, out _);
                        }
                    }, cts.Token);

                    activeTasks[s.SessionId] = task;
                }
            }
            catch (OperationCanceledException)
            {
                break;
            }
            catch (Exception ex)
            {
                await Console.Error.WriteLineAsync($"[dca-host] Poll error: {ex.Message}");
            }

            try
            {
                await Task.Delay(TimeSpan.FromMilliseconds(1500), cts.Token);
            }
            catch (OperationCanceledException)
            {
                break;
            }
        }

        return 0;
    }

    private static async Task<int> RunInspectAsync(string path, bool strict)
    {
        if (!File.Exists(path))
        {
            await Console.Error.WriteLineAsync($"[dca-host] File not found: {path}");
            return 1;
        }

        var bytes = await File.ReadAllBytesAsync(path);
        using var report = DcaPackageLoader.LoadAndInspect(bytes);
        var payload = new
        {
            app_id = report.AppId,
            display_name = report.DisplayName,
            assembly_name = report.AssemblyName,
            is_64bit_compatible = report.Is64BitCompatible,
            target_applications = report.TargetApplications,
            referenced_assemblies = report.ReferencedAssemblies,
            missing_dependencies = report.MissingDependencies,
            discovered_ui_types = report.DiscoveredUiTypes,
            load_error = report.LoadError,
            loaded_root_control = report.LoadedRootControl is not null,
            hydrated_baml_views = report.HydratedBamlViews,
            live_viewmodel_type = report.LiveViewModel?.GetType().FullName,
            runtime_activation_notes = report.RuntimeActivationNotes,
        };
        Console.WriteLine(JsonSerializer.Serialize(payload, new JsonSerializerOptions { WriteIndented = true }));

        if (strict && (report.MissingDependencies.Count > 0 || report.LoadError is not null))
        {
            return 2;
        }
        return 0;
    }

    private static async Task<int> RunProbeRuntimeAsync(string path)
    {
        if (!File.Exists(path))
        {
            await Console.Error.WriteLineAsync($"[dca-host] File not found: {path}");
            return 1;
        }

        var bytes = await File.ReadAllBytesAsync(path);
        using var dummyApi = new WkxApiClient("http://127.0.0.1:1");
        var ctx = new DcaDeviceContext("probe-dev", "probe-app", dummyApi);
        using var report = DcaPackageLoader.LoadAndInspect(bytes, ctx);

        var vmProps = new Dictionary<string, string?>();
        int boundControlCount = 0;
        int boundCommandCount = 0;
        IReadOnlyList<string> boundBindings = [];
        IReadOnlyList<string> boundCommands = [];

        if (report.LiveViewModel is not null)
        {
            foreach (var p in report.LiveViewModel.GetType().GetProperties(
                System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Instance))
            {
                if (!p.CanRead || p.GetIndexParameters().Length > 0) continue;
                try
                {
                    var val = p.GetValue(report.LiveViewModel);
                    vmProps[$"{p.Name} ({p.PropertyType.Name})"] = val?.ToString();
                }
                catch (Exception ex)
                {
                    vmProps[$"{p.Name} ({p.PropertyType.Name})"] = $"<{ex.InnerException?.GetType().Name ?? ex.GetType().Name}>";
                }
            }

            if (report.LoadedRootControl is not null)
            {
                using var bridge = new LiveViewModelBridge(
                    report.LoadedRootControl,
                    report.LiveViewModel,
                    () => Task.CompletedTask);
                boundControlCount = bridge.BoundControlCount;
                boundCommandCount = bridge.BoundCommandCount;
                boundBindings = bridge.BoundBindings;
                boundCommands = bridge.BoundCommandNames;
            }
        }

        var clickWiredTargets = new List<string>();
        var clickProbeResults = new List<string>();
        var clickProbeExceptions = new List<string>();

        if (report.LiveRootView is not null)
        {
            const System.Reflection.BindingFlags AnyInst =
                System.Reflection.BindingFlags.Instance |
                System.Reflection.BindingFlags.Public |
                System.Reflection.BindingFlags.NonPublic;

            EventHandler<System.Runtime.ExceptionServices.FirstChanceExceptionEventArgs>? fce = (_, args) =>
            {
                if (clickProbeExceptions.Count >= 25) return;
                var e = args.Exception;
                var frames = e.StackTrace?
                .Split('\n', StringSplitOptions.RemoveEmptyEntries)
                .Select(f => f.Trim())
                .Take(6)
                .ToArray();
            var frame = frames is { Length: > 0 } ? string.Join(" <- ", frames) : null;
                var msg = frame is null
                    ? $"{e.GetType().FullName}: {e.Message.Split('\n')[0].Trim()}"
                    : $"{e.GetType().FullName}: {e.Message.Split('\n')[0].Trim()} @ {frame}";
                if (!clickProbeExceptions.Contains(msg))
                {
                    clickProbeExceptions.Add(msg);
                }
            };
            AppDomain.CurrentDomain.FirstChanceException += fce;
            try
            {
                var rootType = report.LiveRootView.GetType();
                var pfAsm = rootType.Assembly.GetReferencedAssemblies()
                    .Select(n => report.LoadContext?.LoadFromAssemblyName(n))
                    .FirstOrDefault(a => a?.GetName().Name == "PresentationFramework")
                    ?? report.LoadContext?.LoadFromAssemblyName(new System.Reflection.AssemblyName("PresentationFramework"));
                var wpfAppType = pfAsm?.GetType("System.Windows.Application");
                var connLogList = wpfAppType?.GetProperty("ConnectionLog", System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Static)?.GetValue(null) as System.Collections.IList;

                try
                {
                    rootType.GetMethod("RaiseLoaded", System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Instance)?.Invoke(report.LiveRootView, null);
                }
                catch (Exception ex)
                {
                    var rootEx = ex.InnerException ?? ex;
                    var frames = (rootEx.StackTrace ?? string.Empty)
                        .Split('\n', StringSplitOptions.RemoveEmptyEntries)
                        .Take(3)
                        .Select(f => f.Trim());
                    clickProbeResults.Add($"RaiseLoaded() threw {rootEx.GetType().Name}: {rootEx.Message.Split('\n')[0].Trim()} [{string.Join(" | ", frames)}]");
                }

                var connectedRaw = rootType.GetProperty("ConnectedControls", System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Instance)?.GetValue(report.LiveRootView) as System.Collections.IEnumerable;
                var connectedByName = new Dictionary<string, object>(StringComparer.OrdinalIgnoreCase);
                if (connectedRaw is not null)
                {
                    foreach (var tuple in connectedRaw)
                    {
                        var tt = tuple.GetType();
                        var cid = (int)(tt.GetField("Item1")?.GetValue(tuple) ?? 0);
                        var name = tt.GetField("Item2")?.GetValue(tuple) as string ?? string.Empty;
                        var target = tt.GetField("Item3")?.GetValue(tuple);
                        if (target is null) continue;
                        if (!string.IsNullOrEmpty(name))
                        {
                            connectedByName[name] = target;
                        }
                        var hasClickProp = target.GetType().GetProperty("HasClickHandlers", AnyInst);
                        if (hasClickProp?.GetValue(target) is true)
                        {
                            clickWiredTargets.Add($"#{cid} '{name}' ({target.GetType().Name})");
                        }
                    }
                }

                connectedByName.TryGetValue("contentView", out var contentViewObj);
                var contentProp = contentViewObj?.GetType().GetProperty("Content", System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Instance);
                clickProbeResults.Add($"After RaiseLoaded: contentView.Content => {contentProp?.GetValue(contentViewObj)?.GetType().FullName ?? "null"}");

                string[] probeButtons =
                [
                    "toolStripButtonCommissioning",
                    "toolStripButtonScenes",
                    "toolStripButtonTemplates",
                    "toolStripButtonAbout",
                ];

                foreach (var btnName in probeButtons)
                {
                    if (!connectedByName.TryGetValue(btnName, out var btnObj))
                    {
                        clickProbeResults.Add($"{btnName}: not found in ConnectedControls");
                        continue;
                    }
                    var logStart = connLogList?.Count ?? 0;
                    var clickMethod = btnObj.GetType().GetMethod("InvokeClick", AnyInst)
                        ?? btnObj.GetType().GetMethod("RaiseClick", AnyInst);
                    if (clickMethod is null)
                    {
                        clickProbeResults.Add($"{btnName}: no InvokeClick/RaiseClick method");
                        continue;
                    }
                    try
                    {
                        clickMethod.Invoke(btnObj, null);
                        var newContentObj = contentProp?.GetValue(contentViewObj);
                        var newContent = newContentObj?.GetType().FullName ?? "null";
                        var newConns = connLogList is not null ? connLogList.Count - logStart : 0;
                        clickProbeResults.Add($"{btnName}: ok -> contentView.Content={newContent}, newConnections={newConns}");

                        if (btnName == "toolStripButtonCommissioning" && newContentObj is not null)
                        {
                            var childConnectedRaw = newContentObj.GetType()
                                .GetProperty("ConnectedControls", System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Instance)
                                ?.GetValue(newContentObj) as System.Collections.IEnumerable;
                            var childByName = new Dictionary<string, object>(StringComparer.OrdinalIgnoreCase);
                            if (childConnectedRaw is not null)
                            {
                                foreach (var tuple in childConnectedRaw)
                                {
                                    var tt = tuple.GetType();
                                    var cname = tt.GetField("Item2")?.GetValue(tuple) as string;
                                    var ctarget = tt.GetField("Item3")?.GetValue(tuple);
                                    if (!string.IsNullOrWhiteSpace(cname) && ctarget is not null)
                                    {
                                        childByName[cname] = ctarget;
                                    }
                                }
                            }

                            foreach (var childBtnName in new[] { "toolStripButtonStatus", "toolStripButtonNewInstallation" })
                            {
                                if (!childByName.TryGetValue(childBtnName, out var childBtn))
                                {
                                    clickProbeResults.Add($"  child:{childBtnName}: not found in CommissioningView.ConnectedControls");
                                    continue;
                                }
                                var childClick = childBtn.GetType().GetMethod("InvokeClick", AnyInst)
                                    ?? childBtn.GetType().GetMethod("RaiseClick", AnyInst);
                                if (childClick is null)
                                {
                                    clickProbeResults.Add($"  child:{childBtnName}: no InvokeClick/RaiseClick");
                                    continue;
                                }
                                try
                                {
                                    childClick.Invoke(childBtn, null);
                                    clickProbeResults.Add($"  child:{childBtnName}: ok");
                                }
                                catch (Exception cex)
                                {
                                    var croot = cex.InnerException ?? cex;
                                    clickProbeResults.Add($"  child:{childBtnName}: threw {croot.GetType().Name}: {croot.Message.Split('\n')[0].Trim()}");
                                }
                            }
                        }
                    }
                    catch (Exception ex)
                    {
                        var rootEx = ex.InnerException ?? ex;
                        clickProbeResults.Add($"{btnName}: threw {rootEx.GetType().Name}: {rootEx.Message.Split('\n')[0].Trim()}");
                    }
                }

                if (connLogList is not null && connLogList.Count > 18)
                {
                    var extra = new List<string>();
                    for (var idx = 18; idx < Math.Min(connLogList.Count, 80); idx++)
                    {
                        if (connLogList[idx] is string s) extra.Add(s);
                    }
                    if (extra.Count > 0)
                    {
                        clickProbeResults.Add($"ChildConnections ({extra.Count}): [{string.Join("; ", extra)}]");
                    }
                }
            }
            finally
            {
                AppDomain.CurrentDomain.FirstChanceException -= fce;
            }
        }

        var payload = new
        {
            app_id = report.AppId,
            assembly_name = report.AssemblyName,
            live_viewmodel_type = report.LiveViewModel?.GetType().FullName,
            live_viewmodel_properties = vmProps,
            bound_control_count = boundControlCount,
            bound_command_count = boundCommandCount,
            bound_bindings = boundBindings,
            bound_commands = boundCommands,
            click_wired_targets = clickWiredTargets,
            click_probe_results = clickProbeResults,
            click_probe_exceptions = clickProbeExceptions,
            runtime_activation_notes = report.RuntimeActivationNotes,
            missing_dependencies = report.MissingDependencies,
            load_error = report.LoadError,
        };
        Console.WriteLine(JsonSerializer.Serialize(payload, new JsonSerializerOptions { WriteIndented = true }));
        return report.LoadError is null ? 0 : 2;
    }

    private static async Task<int> RunVerifyUiAsync(string path)
    {
        if (!File.Exists(path))
        {
            await Console.Error.WriteLineAsync($"[dca-host] File not found: {path}");
            return 1;
        }

        var bytes = await File.ReadAllBytesAsync(path);
        using var dummyApi = new WkxApiClient("http://127.0.0.1:1");
        var ctx = new DcaDeviceContext("verify-dev", "verify-app", dummyApi);
        using var report = DcaPackageLoader.LoadAndInspect(bytes, ctx);

        if (report.MissingDependencies.Count > 0 || report.LoadError is not null || report.LoadedRootControl is null)
        {
            await Console.Error.WriteLineAsync(
                $"[verify-ui] Load failed: missing={report.MissingDependencies.Count}, error={report.LoadError ?? "none"}, root={report.LoadedRootControl is not null}");
            return 2;
        }

        var ui = SessionRunner.BuildSessionUi(
            report,
            null,
            ctx,
            () => Task.CompletedTask,
            null,
            null,
            null,
            (_, _, buttons, _) => Task.FromResult(buttons.Contains("OK") && !buttons.Contains("Yes") ? "OK" : "Yes"),
            (_, _, _, closeAction) => closeAction());
        _ = ui.SerializeUiTreeMessage();

        var dcaView = ui.Root.Children.FirstOrDefault(c => c.Text == "DCA View")
            ?? throw new InvalidOperationException("DCA View tab missing");

        var allNodes = new List<UiControl>();
        void Collect(UiControl c)
        {
            allNodes.Add(c);
            foreach (var ch in c.Children) Collect(ch);
        }
        Collect(dcaView);

        string[] bannedTokens =
        [
            "toolStripButton",
            "KnownType",
            "Attr",
            "DataGrid",
            "ActiveDevice.",
            "ActiveChannel.",
            "StatusMessage",
            "treeView",
            "combo",
            "cbAuto",
            "Column 1",
            "Menu Item",
        ];

        string[] bannedTabs = ["Confirm", "MsgBox", "About", "Colorrgbw", "Select Colour"];

        var failures = new List<string>();
        var workspaceTabs = allNodes.OfType<UiTabs>().FirstOrDefault();
        var verifiedTabs = workspaceTabs?.Children.Select(p => p.Text ?? string.Empty).ToList() ?? [];
        if (verifiedTabs.Count == 0)
        {
            failures.Add("No primary workspace tabs found inside DCA View.");
        }
        bool IsDescendant(UiControl ancestor, UiControl target)
        {
            foreach (var ch in ancestor.Children)
            {
                if (ReferenceEquals(ch, target) || IsDescendant(ch, target)) return true;
            }
            return false;
        }
        if (workspaceTabs is not null &&
            allNodes.OfType<UiToolbar>().Any(tb => !IsDescendant(workspaceTabs, tb)) &&
            !workspaceTabs.HideTabBar)
        {
            failures.Add("Duplicate navigation tab bar visible alongside shell toolbar (HideTabBar should be true).");
        }
        foreach (var tabTitle in verifiedTabs)
        {
            if (bannedTabs.Any(b => tabTitle.Contains(b, StringComparison.OrdinalIgnoreCase)))
            {
                failures.Add($"Auxiliary/modal tab leaked into primary workspace tabs: '{tabTitle}'");
            }
        }

        foreach (var node in allNodes)
        {
            var valuesToCheck = new List<(string Field, string? Val)>
            {
                ("text", node.Text),
                ("value", (node as UiTextBox)?.Value ?? (node as UiComboBox)?.Value),
            };
            if (node is UiDataGrid dgCheck)
            {
                foreach (var col in dgCheck.Columns)
                {
                    valuesToCheck.Add(("column", col));
                }
            }

            foreach (var (field, val) in valuesToCheck)
            {
                if (string.IsNullOrEmpty(val)) continue;
                foreach (var banned in bannedTokens)
                {
                    if (val.Contains(banned, StringComparison.Ordinal))
                    {
                        failures.Add($"Node {node.Id} ({node.Kind}) {field}='{val}' contains raw token '{banned}'");
                    }
                }
            }
        }

        var grids = allNodes.OfType<UiDataGrid>().ToList();
        if (grids.Count == 0) failures.Add("Expected at least 1 DataGrid in DCA View.");
        foreach (var dg in grids)
        {
            if (dg.Columns.Count == 0 || dg.Columns.Any(string.IsNullOrWhiteSpace))
            {
                failures.Add($"DataGrid {dg.Id} has empty column headers.");
            }
            if (dg.Rows.Count == 0)
            {
                failures.Add($"DataGrid {dg.Id} ({string.Join(", ", dg.Columns)}) has 0 rows.");
            }
            else if (dg.Rows.Any(r => r.Count != dg.Columns.Count))
            {
                failures.Add($"DataGrid {dg.Id} has row column-count mismatch.");
            }
        }

        var combos = allNodes.OfType<UiComboBox>().ToList();
        if (combos.Count == 0) failures.Add("Expected at least 1 ComboBox in DCA View.");
        foreach (var cb in combos)
        {
            if (cb.Options.Count == 0 || string.IsNullOrWhiteSpace(cb.Value))
            {
                failures.Add($"ComboBox {cb.Id} ('{cb.Text}') has empty options or empty value.");
            }
        }

        var buttons = allNodes.OfType<UiButton>().ToList();
        if (buttons.Count == 0) failures.Add("Expected interactive buttons in DCA View.");
        foreach (var btn in buttons)
        {
            var clickEvt = JsonSerializer.Serialize(new { type = "event", node_id = btn.Id, @event = "click" });
            if (!await ui.DispatchBrowserEventAsync(clickEvt))
            {
                failures.Add($"Button {btn.Id} ('{btn.Text}') is not interactive (OnClick missing).");
            }
        }

        // Verify navigation button switches workspaceTabs.SelectedIndex
        if (workspaceTabs is not null && verifiedTabs.Count > 1)
        {
            var targetTab = verifiedTabs[1];
            var navBtn = buttons.FirstOrDefault(b => string.Equals(b.Text, targetTab, StringComparison.OrdinalIgnoreCase));
            if (navBtn is null)
            {
                failures.Add($"Expected navigation button matching tab '{targetTab}'.");
            }
            else
            {
                workspaceTabs.SelectedIndex = 0;
                var clickNav = JsonSerializer.Serialize(new { type = "event", node_id = navBtn.Id, @event = "click" });
                await ui.DispatchBrowserEventAsync(clickNav);
                if (workspaceTabs.SelectedIndex != 1)
                {
                    failures.Add($"Clicking nav button '{navBtn.Text}' did not switch SelectedIndex to 1 (got {workspaceTabs.SelectedIndex}).");
                }
            }
        }

        // Verify ComboBox selection & DataGrid row_select dispatch
        if (combos.Count > 0)
        {
            var firstCb = combos[0];
            var nextOpt = firstCb.Options.Count > 1 ? firstCb.Options[1] : firstCb.Options[0];
            var cbEvt = JsonSerializer.Serialize(new { type = "event", node_id = firstCb.Id, @event = "change", value = nextOpt });
            if (!await ui.DispatchBrowserEventAsync(cbEvt) || firstCb.Value != nextOpt)
            {
                failures.Add($"ComboBox {firstCb.Id} failed change dispatch.");
            }
        }
        if (grids.Count > 0)
        {
            var firstDg = grids[0];
            var rowEvt = JsonSerializer.Serialize(new { type = "event", node_id = firstDg.Id, @event = "row_select", value = 0 });
            if (!await ui.DispatchBrowserEventAsync(rowEvt) || firstDg.SelectedIndex != 0)
            {
                failures.Add($"DataGrid {firstDg.Id} failed row_select dispatch.");
            }
        }

        // Verify real configuration round-trips across Description Editor, Commissioning, and Scenes
        var textBoxes = allNodes.OfType<UiTextBox>().ToList();
        var groupDescBtn = buttons.FirstOrDefault(b => string.Equals(b.Text, "Group Descriptions", StringComparison.OrdinalIgnoreCase));
        var descGrid = grids.FirstOrDefault(g => g.Columns.Count == 2 && g.Columns.Contains("Description"));
        var descInput = textBoxes.FirstOrDefault(t => string.Equals(t.Text, "Selected Description", StringComparison.OrdinalIgnoreCase));
        var saveDescBtn = buttons.FirstOrDefault(b => string.Equals(b.Text, "Save Description", StringComparison.OrdinalIgnoreCase));
        var commMainGrid = grids.FirstOrDefault(g => string.Equals(g.ControlName, "dataGrid1", StringComparison.OrdinalIgnoreCase) && g.Columns.Count >= 5)
            ?? grids.FirstOrDefault(g => g.Columns.Contains("Commissioning"));

        if (groupDescBtn is null || descGrid is null || descInput is null || saveDescBtn is null || commMainGrid is null)
        {
            failures.Add("Missing expected Description Editor or Commissioning controls for configuration round-trip.");
        }
        else
        {
            await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = groupDescBtn.Id, @event = "click" }));
            await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = descGrid.Id, @event = "row_select", value = 0 }));
            await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = descInput.Id, @event = "change", value = "Kitchen Ceiling" }));
            await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = saveDescBtn.Id, @event = "click" }));

            var inDescGrid = descGrid.Rows.Any(r => r.Any(c => c.Contains("Kitchen Ceiling", StringComparison.Ordinal)));
            var inCommGrid = commMainGrid.Rows.Any(r => r.Any(c => c.Contains("Kitchen Ceiling", StringComparison.Ordinal)));
            if (!inDescGrid || !inCommGrid)
            {
                failures.Add("Description Editor mutation did not propagate to Description and Commissioning grids.");
            }
        }

        var ecgDescBox = textBoxes.FirstOrDefault(t => string.Equals(t.Text, "ECG Description", StringComparison.OrdinalIgnoreCase));
        var applyEcgBtn = buttons.FirstOrDefault(b => string.Equals(b.Text, "Apply ECG Changes", StringComparison.OrdinalIgnoreCase));
        if (ecgDescBox is null || applyEcgBtn is null || commMainGrid is null)
        {
            failures.Add("Missing Apply ECG Changes button, ECG Description input, or Commissioning table.");
        }
        else
        {
            await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = commMainGrid.Id, @event = "row_select", value = 0 }));
            await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = ecgDescBox.Id, @event = "change", value = "Hallway Fixture" }));
            await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = applyEcgBtn.Id, @event = "click" }));
            if (!commMainGrid.Rows.Any(r => r.Any(c => c.Contains("Hallway Fixture", StringComparison.Ordinal))))
            {
                failures.Add("Apply ECG Changes did not update ECG description in Commissioning grid.");
            }
        }

        var sceneCombo = combos.FirstOrDefault(c => string.Equals(c.Text, "Scene", StringComparison.OrdinalIgnoreCase));
        var sceneDescBox = textBoxes.FirstOrDefault(t => string.Equals(t.Text, "Scene Description", StringComparison.OrdinalIgnoreCase));
        if (sceneCombo is null || sceneDescBox is null)
        {
            failures.Add("Missing Scene selector or Scene Description textbox.");
        }
        else
        {
            await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = sceneCombo.Id, @event = "change", value = "Scene 2" }));
            await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = sceneDescBox.Id, @event = "change", value = "Movie Night" }));
            await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = sceneCombo.Id, @event = "change", value = "Scene 1" }));
            await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = sceneCombo.Id, @event = "change", value = "Scene 2" }));
            if (sceneDescBox.Value != "Movie Night")
            {
                failures.Add($"Scene 2 description did not persist across scene switch (got '{sceneDescBox.Value}').");
            }
        }

        var resultPayload = new
        {
            app_id = report.AppId,
            verified_tabs = verifiedTabs,
            datagrid_count = grids.Count,
            combobox_count = combos.Count,
            button_count = buttons.Count,
            failures,
        };
        Console.WriteLine(JsonSerializer.Serialize(resultPayload, new JsonSerializerOptions { WriteIndented = true }));

        if (failures.Count > 0)
        {
            return 2;
        }
        Console.WriteLine("==> DCA UI usability verification PASSED!");
        return 0;
    }

    private static async Task<int> RunExerciseUiAsync(
        string path,
        string? explicitServerUrl,
        string deviceId)
    {
        if (!File.Exists(path))
        {
            await Console.Error.WriteLineAsync($"[dca-host] File not found: {path}");
            return 1;
        }

        HttpListener? mockListener = null;
        CancellationTokenSource? mockCts = null;
        Task? mockTask = null;
        string effectiveServerUrl;
        var binaryBlobs = new ConcurrentDictionary<string, byte[]>(StringComparer.OrdinalIgnoreCase);

        if (!string.IsNullOrWhiteSpace(explicitServerUrl))
        {
            effectiveServerUrl = explicitServerUrl;
        }
        else
        {
            var probeSocket = new TcpListener(IPAddress.Loopback, 0);
            probeSocket.Start();
            var port = ((IPEndPoint)probeSocket.LocalEndpoint).Port;
            probeSocket.Stop();

            effectiveServerUrl = $"http://127.0.0.1:{port}";
            mockListener = new HttpListener();
            mockListener.Prefixes.Add($"{effectiveServerUrl}/");
            mockListener.Start();
            mockCts = new CancellationTokenSource();
            mockTask = Task.Run(() => ServeMockWkxServerAsync(mockListener, deviceId, binaryBlobs, mockCts.Token));
        }

        var buttonsClicked = new List<string>();
        var toasts = new List<string>();
        var dialogsShown = new List<string>();
        var modalWindowsShown = new List<string>();
        var nativeErrors = new List<string>();
        var fceList = new List<string>();

        EventHandler<System.Runtime.ExceptionServices.FirstChanceExceptionEventArgs>? fceHandler = (_, args) =>
        {
            var e = args.Exception;
            var frames = e.StackTrace?
                .Split('\n', StringSplitOptions.RemoveEmptyEntries)
                .Select(f => f.Trim())
                .Take(6)
                .ToArray();
            var frame = frames is { Length: > 0 } ? string.Join(" <- ", frames) : null;
            var entry = frame is null
                ? $"{e.GetType().Name}: {e.Message.Split('\n')[0].Trim()}"
                : $"{e.GetType().Name}: {e.Message.Split('\n')[0].Trim()} @ {frame}";
            lock (fceList)
            {
                if (fceList.Count < 40 && !fceList.Contains(entry))
                {
                    fceList.Add(entry);
                }
            }
        };

        try
        {
            using var api = new WkxApiClient(effectiveServerUrl);
            var ctx = new DcaDeviceContext(deviceId, "M0083-A0158", api);
            DeviceDcaInfoDto? deviceInfo = null;
            try
            {
                deviceInfo = await api.GetDeviceDcaInfoAsync(deviceId);
                var rec = await api.GetDeviceAsync(deviceId);
                if (rec is not null)
                {
                    if (!string.IsNullOrWhiteSpace(rec.IndividualAddress)) ctx.IndividualAddress = rec.IndividualAddress;
                    if (!string.IsNullOrWhiteSpace(rec.Name)) ctx.DeviceName = rec.Name;
                    if (!string.IsNullOrWhiteSpace(rec.ApplicationProgramId)) ctx.ApplicationProgramId = rec.ApplicationProgramId;
                }
            }
            catch (Exception ex)
            {
                nativeErrors.Add($"Failed to query device metadata from {effectiveServerUrl}: {ex.Message}");
            }

            var bytes = await File.ReadAllBytesAsync(path);
            AppDomain.CurrentDomain.FirstChanceException += fceHandler;
            using var report = DcaPackageLoader.LoadAndInspect(bytes, ctx);

            if (report.MissingDependencies.Count > 0 || report.LoadError is not null || report.LoadedRootControl is null)
            {
                nativeErrors.Add($"Load failed: missing={report.MissingDependencies.Count}, error={report.LoadError ?? "none"}, root={report.LoadedRootControl is not null}");
            }
            else
            {
                Task RecordToast(string message, string level)
                {
                    var line = $"[{level}] {message}";
                    lock (toasts)
                    {
                        toasts.Add(line);
                    }
                    if (string.Equals(level, "warn", StringComparison.OrdinalIgnoreCase) ||
                        message.Contains("Native handler", StringComparison.OrdinalIgnoreCase) ||
                        message.Contains("Error:", StringComparison.OrdinalIgnoreCase) ||
                        message.Contains("Exception", StringComparison.OrdinalIgnoreCase))
                    {
                        lock (nativeErrors)
                        {
                            if (!nativeErrors.Contains(line)) nativeErrors.Add(line);
                        }
                    }
                    return Task.CompletedTask;
                }

                var declineNextNewInstall = true;
                Task<string> HandleExerciseDialogAsync(string title, string message, string[] buttons, string icon)
                {
                    var answer = buttons.Contains("OK") && !buttons.Contains("Yes")
                        ? "OK"
                        : "Yes";
                    if (declineNextNewInstall && message.Contains("New Installation", StringComparison.OrdinalIgnoreCase) && buttons.Contains("No"))
                    {
                        answer = "No";
                        declineNextNewInstall = false;
                    }
                    lock (dialogsShown)
                    {
                        dialogsShown.Add($"[{icon}] {title}: {message.Replace("\n", " ")} [{string.Join("/", buttons)}] => {answer}");
                    }
                    return Task.FromResult(answer);
                }

                void HandleExerciseModalOpen(string windowId, string title, UiControl? root, Action closeAction)
                {
                    var btns = new List<string>();
                    if (root is not null)
                    {
                        var st = new Stack<UiControl>();
                        st.Push(root);
                        while (st.Count > 0)
                        {
                            var cur = st.Pop();
                            if (cur is UiButton b) btns.Add(b.Text ?? b.ControlName ?? "btn");
                            foreach (var ch in cur.Children) st.Push(ch);
                        }
                    }
                    lock (modalWindowsShown)
                    {
                        modalWindowsShown.Add($"{title} (hasRoot={root is not null}, buttons=[{string.Join(", ", btns)}])");
                    }
                    _ = Task.Run(async () =>
                    {
                        await Task.Delay(120);
                        closeAction();
                    });
                }

                var ui = SessionRunner.BuildSessionUi(
                    report,
                    deviceInfo,
                    ctx,
                    () => Task.CompletedTask,
                    null,
                    RecordToast,
                    null,
                    HandleExerciseDialogAsync,
                    HandleExerciseModalOpen);
                _ = ui.SerializeUiTreeMessage();

                var sdkAsmForTrace = report.LoadContext?.Assemblies.FirstOrDefault(a => a.GetName().Name == "Knx.Ets.Sdk");
                var shimTraceForExercise = sdkAsmForTrace?.GetType("Knx.Ets.Sdk.ShimTrace");
                shimTraceForExercise?.GetMethod("Clear")?.Invoke(null, null);
                shimTraceForExercise?.GetProperty("Enabled")?.SetValue(null, true);

                var allNodes = new List<UiControl>();
                void Collect(UiControl c)
                {
                    allNodes.Add(c);
                    foreach (var ch in c.Children) Collect(ch);
                }
                Collect(ui.Root);

                var buttons = allNodes.OfType<UiButton>().ToList();
                var combos = allNodes.OfType<UiComboBox>().ToList();
                var textBoxes = allNodes.OfType<UiTextBox>().ToList();
                var grids = allNodes.OfType<UiDataGrid>().ToList();
                var checkBoxes = allNodes.OfType<UiCheckBox>().ToList();

                async Task ClickByMatchAsync(Func<UiButton, bool> pred, string label)
                {
                    var btn = buttons.FirstOrDefault(pred);
                    if (btn is null)
                    {
                        nativeErrors.Add($"Missing button: {label}");
                        return;
                    }
                    var evt = JsonSerializer.Serialize(new { type = "event", node_id = btn.Id, @event = "click" });
                    var handled = await ui.DispatchBrowserEventAsync(evt);
                    buttonsClicked.Add($"{label} ({btn.ControlName ?? btn.Text ?? btn.Id}) => handled={handled}");
                    if (!handled)
                    {
                        nativeErrors.Add($"Button '{label}' click returned handled=false");
                    }
                    await Task.Delay(30);
                }

                // 1. Top-level toolbar buttons + Commissioning workflow
                await ClickByMatchAsync(b => string.Equals(b.Text, "Commissioning", StringComparison.OrdinalIgnoreCase), "Commissioning");
                await ClickByMatchAsync(
                    b => string.Equals(b.ControlName, "toolStripButtonStatus", StringComparison.OrdinalIgnoreCase) ||
                         string.Equals(b.Text, "Status", StringComparison.OrdinalIgnoreCase),
                    "Status");
                await ClickByMatchAsync(
                    b => string.Equals(b.ControlName, "toolStripButtonSync", StringComparison.OrdinalIgnoreCase) ||
                         string.Equals(b.Text, "Sync", StringComparison.OrdinalIgnoreCase),
                    "Sync");

                // Exercise New Installation confirmation cancel ("No") then confirm ("Yes")
                shimTraceForExercise?.GetMethod("Clear")?.Invoke(null, null);
                await ClickByMatchAsync(b => string.Equals(b.Text, "New Installation", StringComparison.OrdinalIgnoreCase), "New Installation (No)");
                var noTraces = shimTraceForExercise?.GetMethod("Drain")?.Invoke(null, null) as IEnumerable<string>;
                if (noTraces is not null && noTraces.Any(t => t.Contains("WriteProperty", StringComparison.Ordinal)))
                {
                    nativeErrors.Add("New Installation sent KNX WriteProperty even after user clicked No");
                }
                await ClickByMatchAsync(b => string.Equals(b.Text, "New Installation", StringComparison.OrdinalIgnoreCase), "New Installation (Yes)");
                await Task.Delay(200);
                await ClickByMatchAsync(b => string.Equals(b.Text, "Post Installation", StringComparison.OrdinalIgnoreCase), "Post Installation");
                await ClickByMatchAsync(
                    b => string.Equals(b.ControlName, "toolStripButtonReplace", StringComparison.OrdinalIgnoreCase) ||
                         string.Equals(b.Text, "Replace", StringComparison.OrdinalIgnoreCase),
                    "Replace");

                var commGrid = grids.FirstOrDefault(g => string.Equals(g.ControlName, "dataGrid1", StringComparison.OrdinalIgnoreCase) && g.Columns.Count >= 5)
                    ?? grids.FirstOrDefault(g => g.Columns.Contains("Commissioning"));
                if (commGrid is not null)
                {
                    await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = commGrid.Id, @event = "row_select", value = 0 }));
                }
                var ecgDesc = textBoxes.FirstOrDefault(t => string.Equals(t.Text, "ECG Description", StringComparison.OrdinalIgnoreCase));
                if (ecgDesc is not null)
                {
                    await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = ecgDesc.Id, @event = "change", value = "Hallway Spot" }));
                }
                await ClickByMatchAsync(b => string.Equals(b.Text, "Apply ECG Changes", StringComparison.OrdinalIgnoreCase), "Apply ECG Changes");

                // 2. Scenes workflow
                await ClickByMatchAsync(b => string.Equals(b.Text, "Scenes", StringComparison.OrdinalIgnoreCase), "Scenes");
                foreach (var cbName in new[] { "comboSceneItems", "comboFadeTime", "comboKnxScene" })
                {
                    var cb = combos.FirstOrDefault(c => string.Equals(c.ControlName, cbName, StringComparison.OrdinalIgnoreCase));
                    if (cb is not null && cb.Options.Count > 1)
                    {
                        await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = cb.Id, @event = "change", value = cb.Options[1] }));
                    }
                }
                await ClickByMatchAsync(b => string.Equals(b.Text, "Add / Update Member", StringComparison.OrdinalIgnoreCase), "Add / Update Member");
                await ClickByMatchAsync(
                    b => string.Equals(b.ControlName, "toolStripButtonSceneExec", StringComparison.OrdinalIgnoreCase) ||
                         string.Equals(b.Text, "Execute Scene", StringComparison.OrdinalIgnoreCase),
                    "Execute Scene");

                // Click Scenes' Download button specifically (ControlName or parent panel)
                var scenesDownload = buttons.FirstOrDefault(b => string.Equals(b.ControlName, "toolStripButtonDownload", StringComparison.OrdinalIgnoreCase))
                    ?? buttons.Where(b => string.Equals(b.Text, "Download", StringComparison.OrdinalIgnoreCase)).FirstOrDefault();
                if (scenesDownload is not null)
                {
                    await ClickByMatchAsync(b => ReferenceEquals(b, scenesDownload), "Scenes Download");
                }

                // 3. Templates workflow
                await ClickByMatchAsync(
                    b => string.Equals(b.ControlName, "toolStripButtonTemplates", StringComparison.OrdinalIgnoreCase) ||
                         string.Equals(b.Text, "Templates", StringComparison.OrdinalIgnoreCase),
                    "Templates");
                foreach (var cbName in new[] { "comboTplItems", "comboTplMode" })
                {
                    var cb = combos.FirstOrDefault(c => string.Equals(c.ControlName, cbName, StringComparison.OrdinalIgnoreCase));
                    if (cb is not null && cb.Options.Count > 1)
                    {
                        await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = cb.Id, @event = "change", value = cb.Options[1] }));
                    }
                }
                if (checkBoxes.Count > 0)
                {
                    await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = checkBoxes[0].Id, @event = "change", value = !checkBoxes[0].Checked }));
                }
                await ClickByMatchAsync(b => string.Equals(b.Text, "Add Schedule Entry", StringComparison.OrdinalIgnoreCase), "Add Schedule Entry");
                var tplDownload = buttons.LastOrDefault(b => string.Equals(b.ControlName, "toolStripButtonDownload", StringComparison.OrdinalIgnoreCase))
                    ?? buttons.Where(b => string.Equals(b.Text, "Download", StringComparison.OrdinalIgnoreCase)).LastOrDefault();
                if (tplDownload is not null)
                {
                    await ClickByMatchAsync(b => ReferenceEquals(b, tplDownload), "Templates Download");
                }

                // 4. Extras & Description Editor workflow
                if (buttons.Any(b => string.Equals(b.Text, "Extras", StringComparison.OrdinalIgnoreCase)))
                {
                    await ClickByMatchAsync(b => string.Equals(b.Text, "Extras", StringComparison.OrdinalIgnoreCase), "Extras");
                }
                else
                {
                    var descTabs = allNodes.OfType<UiTabs>().FirstOrDefault(t =>
                        t.Children.Any(p => string.Equals(p.Text, "Description Editor", StringComparison.OrdinalIgnoreCase)));
                    if (descTabs is not null)
                    {
                        var descTabIdx = descTabs.Children.FindIndex(p => string.Equals(p.Text, "Description Editor", StringComparison.OrdinalIgnoreCase));
                        var evt = JsonSerializer.Serialize(new { type = "event", node_id = descTabs.Id, @event = "tab_change", value = descTabIdx });
                        var handled = await ui.DispatchBrowserEventAsync(evt);
                        buttonsClicked.Add($"Description Editor tab => handled={handled}");
                    }
                    else
                    {
                        nativeErrors.Add("Missing button: Extras (and Description Editor tab)");
                    }
                }
                await ClickByMatchAsync(b => string.Equals(b.Text, "ECG Descriptions", StringComparison.OrdinalIgnoreCase), "ECG Descriptions");
                await ClickByMatchAsync(b => string.Equals(b.Text, "Group Descriptions", StringComparison.OrdinalIgnoreCase), "Group Descriptions");
                var descGrid = grids.FirstOrDefault(g => g.Columns.Count == 2 && g.Columns.Contains("Description"));
                if (descGrid is not null)
                {
                    await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = descGrid.Id, @event = "row_select", value = 0 }));
                }
                var selDesc = textBoxes.FirstOrDefault(t => string.Equals(t.Text, "Selected Description", StringComparison.OrdinalIgnoreCase));
                if (selDesc is not null)
                {
                    await ui.DispatchBrowserEventAsync(JsonSerializer.Serialize(new { type = "event", node_id = selDesc.Id, @event = "change", value = "Lobby Ceiling" }));
                }
                await ClickByMatchAsync(b => string.Equals(b.Text, "Save Description", StringComparison.OrdinalIgnoreCase), "Save Description");

                // 5. Return to Commissioning & test Restore after Download has persisted WkxDcaWorkspace.json
                await ClickByMatchAsync(b => string.Equals(b.Text, "Commissioning", StringComparison.OrdinalIgnoreCase), "Commissioning (Restore)");
                await ClickByMatchAsync(b => string.Equals(b.Text, "Restore", StringComparison.OrdinalIgnoreCase), "Restore");

                // 6. About dialog trigger
                await ClickByMatchAsync(b => string.Equals(b.Text, "About", StringComparison.OrdinalIgnoreCase), "About");

                // Wait briefly for any async handlers / BackgroundWorker tasks to flush
                await Task.Delay(250);

                if (shimTraceForExercise is not null)
                {
                    shimTraceForExercise.GetProperty("Enabled")?.SetValue(null, false);
                    if (shimTraceForExercise.GetMethod("Drain")?.Invoke(null, null) is IEnumerable<string> exTraces)
                    {
                        foreach (var tr in exTraces)
                        {
                            toasts.Add($"[shim] {tr}");
                        }
                    }
                }
            }
        }
        finally
        {
            AppDomain.CurrentDomain.FirstChanceException -= fceHandler;
            if (mockCts is not null) mockCts.Cancel();
            mockListener?.Stop();
            if (mockTask is not null)
            {
                try { await mockTask; } catch { /* Listener stopped */ }
            }
            mockListener?.Close();
            mockCts?.Dispose();
        }

        List<string> snapshotExceptions;
        lock (fceList)
        {
            snapshotExceptions = [.. fceList];
        }

        if (dialogsShown.Count < 4)
        {
            nativeErrors.Add($"Expected >= 4 real interactive MessageBox dialogs, got {dialogsShown.Count}");
        }
        if (toasts.Any(t => t.Contains("Completed New Installation for ECG 0..7.", StringComparison.Ordinal)))
        {
            nativeErrors.Add("Synthetic mock New Installation toast still fired alongside native handler");
        }

        var passed = nativeErrors.Count == 0 && snapshotExceptions.Count == 0;
        var summary = new
        {
            server_url = effectiveServerUrl,
            device_id = deviceId,
            buttons_clicked = buttonsClicked,
            dialogs_shown = dialogsShown,
            modal_windows_shown = modalWindowsShown,
            toasts,
            native_errors = nativeErrors,
            first_chance_exceptions = snapshotExceptions,
            passed,
        };
        Console.WriteLine(JsonSerializer.Serialize(summary, new JsonSerializerOptions { WriteIndented = true }));
        return passed ? 0 : 2;
    }

    internal static async Task ServeMockWkxServerAsync(
        HttpListener listener,
        string deviceId,
        ConcurrentDictionary<string, byte[]> binaryBlobs,
        CancellationToken ct)
    {
        var writtenProps = new ConcurrentDictionary<(byte Obj, byte Pid), byte[]>();
        while (!ct.IsCancellationRequested && listener.IsListening)
        {
            HttpListenerContext ctx;
            try
            {
                ctx = await listener.GetContextAsync();
            }
            catch
            {
                break;
            }

            _ = Task.Run(async () =>
            {
                try
                {
                    var req = ctx.Request;
                    var path = req.Url?.AbsolutePath ?? "/";
                    string? bodyText = null;
                    if (req.HasEntityBody)
                    {
                        using var sr = new StreamReader(req.InputStream, Encoding.UTF8);
                        bodyText = await sr.ReadToEndAsync(ct);
                    }

                    int statusCode = 200;
                    string jsonBody = "{}";

                    var devPrefix = $"/api/v1/devices/{Uri.EscapeDataString(deviceId)}";
                    if (req.HttpMethod == "GET" && (path == devPrefix || path == $"/api/v1/devices/{deviceId}"))
                    {
                        jsonBody = JsonSerializer.Serialize(new
                        {
                            id = deviceId,
                            individual_address = "1.1.77",
                            name = "SCN-DA641.04 Exercise",
                            description = "In-process mock device",
                            product_ref_id = "M-0083_H-193-1-O00EF_P-SCN.2DDA641.2E04",
                            application_program_id = "M-0083_A-0155-40-4D9F-O00EF",
                        });
                    }
                    else if (req.HttpMethod == "GET" && path.EndsWith("/dca", StringComparison.Ordinal))
                    {
                        var summaries = binaryBlobs.Select(kv => new
                        {
                            name = kv.Key,
                            size = kv.Value.Length,
                            updated_at = DateTime.UtcNow.ToString("O"),
                        }).ToList();
                        jsonBody = JsonSerializer.Serialize(new
                        {
                            device_id = deviceId,
                            application_program_id = "M-0083_A-0155-40-4D9F-O00EF",
                            matching_apps = Array.Empty<object>(),
                            binary_data = summaries,
                        });
                    }
                    else if (req.HttpMethod == "GET" && path.EndsWith("/schema", StringComparison.Ordinal))
                    {
                        jsonBody = JsonSerializer.Serialize(new
                        {
                            application_id = "M-0083_A-0155-40-4D9F-O00EF",
                            application_name = "SCN-DA641.04",
                            mask_version = "07B0",
                            channels = Array.Empty<object>(),
                            active_com_objects = Array.Empty<object>(),
                            resolved_values = new Dictionary<string, string>(),
                        });
                    }
                    else if (path.Contains("/binary-data/", StringComparison.Ordinal))
                    {
                        var blobName = Uri.UnescapeDataString(path[(path.IndexOf("/binary-data/", StringComparison.Ordinal) + "/binary-data/".Length)..]);
                        if (req.HttpMethod == "PUT" && !string.IsNullOrEmpty(bodyText))
                        {
                            using var bdoc = JsonDocument.Parse(bodyText);
                            var b64 = bdoc.RootElement.GetProperty("data_base64").GetString() ?? string.Empty;
                            binaryBlobs[blobName] = Convert.FromBase64String(b64);
                            jsonBody = JsonSerializer.Serialize(new { name = blobName, data_base64 = b64 });
                        }
                        else if (req.HttpMethod == "GET")
                        {
                            if (binaryBlobs.TryGetValue(blobName, out var data))
                            {
                                jsonBody = JsonSerializer.Serialize(new { name = blobName, data_base64 = Convert.ToBase64String(data) });
                            }
                            else
                            {
                                statusCode = 404;
                                jsonBody = "{\"error\":\"not found\"}";
                            }
                        }
                    }
                    else if (req.HttpMethod == "POST" && path.EndsWith("/knx/property-read", StringComparison.Ordinal))
                    {
                        byte obj = 0;
                        byte pid = 0;
                        var count = 2;
                        if (!string.IsNullOrEmpty(bodyText))
                        {
                            using var pdoc = JsonDocument.Parse(bodyText);
                            if (pdoc.RootElement.TryGetProperty("object_index", out var oProp) && oProp.TryGetByte(out var oVal))
                            {
                                obj = oVal;
                            }
                            if (pdoc.RootElement.TryGetProperty("property_id", out var pProp) && pProp.TryGetByte(out var pVal))
                            {
                                pid = pVal;
                            }
                            if (pdoc.RootElement.TryGetProperty("count", out var cProp) && cProp.TryGetInt32(out var cVal) && cVal > 0)
                            {
                                count = cVal;
                            }
                        }
                        var elemSize = int.TryParse(req.Headers["X-Wkx-Prop-Element-Bytes"], out var hdrElem) && hdrElem > 0
                            ? hdrElem
                            : 1;
                        var expectedBytes = Math.Max(1, count * elemSize);

                        string dataHex;
                        if (writtenProps.TryGetValue((obj, pid), out var stored) && stored.Length > 0)
                        {
                            if (stored.Length == expectedBytes)
                            {
                                dataHex = Convert.ToHexString(stored);
                            }
                            else
                            {
                                var resized = new byte[expectedBytes];
                                Array.Copy(stored, resized, Math.Min(stored.Length, expectedBytes));
                                dataHex = Convert.ToHexString(resized);
                            }
                        }
                        else if ((obj == 0 && pid == 12 && expectedBytes == 2) || (count == 2 && elemSize == 1))
                        {
                            dataHex = "0083";
                        }
                        else
                        {
                            dataHex = new string('0', expectedBytes * 2);
                        }
                        jsonBody = JsonSerializer.Serialize(new { mask_version = "07B0", data_hex = dataHex });
                    }
                    else if (req.HttpMethod == "POST" && path.EndsWith("/knx/property-write", StringComparison.Ordinal))
                    {
                        if (!string.IsNullOrEmpty(bodyText))
                        {
                            using var wdoc = JsonDocument.Parse(bodyText);
                            byte obj = 0;
                            byte pid = 0;
                            if (wdoc.RootElement.TryGetProperty("object_index", out var oProp) && oProp.TryGetByte(out var oVal))
                            {
                                obj = oVal;
                            }
                            if (wdoc.RootElement.TryGetProperty("property_id", out var pProp) && pProp.TryGetByte(out var pVal))
                            {
                                pid = pVal;
                            }
                            if (wdoc.RootElement.TryGetProperty("data_hex", out var dProp) && dProp.GetString() is { Length: > 0 } hex)
                            {
                                try { writtenProps[(obj, pid)] = Convert.FromHexString(hex); } catch { /* ignore malformed hex */ }
                            }
                        }
                        jsonBody = JsonSerializer.Serialize(new { mask_version = "07B0", data_hex = "00" });
                    }
                    else if (req.HttpMethod == "POST" && path.EndsWith("/knx/memory-read", StringComparison.Ordinal))
                    {
                        var len = 16;
                        if (!string.IsNullOrEmpty(bodyText))
                        {
                            using var mdoc = JsonDocument.Parse(bodyText);
                            if (mdoc.RootElement.TryGetProperty("length", out var lProp) && lProp.TryGetInt32(out var lVal) && lVal > 0)
                            {
                                len = lVal;
                            }
                        }
                        jsonBody = JsonSerializer.Serialize(new { mask_version = "07B0", data_hex = new string('0', len * 2) });
                    }
                    else if (req.HttpMethod == "POST" && path.EndsWith("/knx/memory-write", StringComparison.Ordinal))
                    {
                        ushort addr = 0;
                        int bytesWritten = 0;
                        if (!string.IsNullOrEmpty(bodyText))
                        {
                            using var wdoc = JsonDocument.Parse(bodyText);
                            if (wdoc.RootElement.TryGetProperty("address", out var aProp)) aProp.TryGetUInt16(out addr);
                            if (wdoc.RootElement.TryGetProperty("data_hex", out var dProp)) bytesWritten = (dProp.GetString()?.Length ?? 0) / 2;
                        }
                        jsonBody = JsonSerializer.Serialize(new { mask_version = "07B0", address = addr, bytes_written = bytesWritten, verified = true });
                    }
                    else if (req.HttpMethod == "POST" && path.EndsWith("/knx/restart", StringComparison.Ordinal))
                    {
                        jsonBody = JsonSerializer.Serialize(new { mask_version = "07B0", restarted = true });
                    }
                    else if (req.HttpMethod == "POST" && path.EndsWith("/knx/function-property", StringComparison.Ordinal))
                    {
                        jsonBody = JsonSerializer.Serialize(new { mask_version = "07B0", return_code = (byte)0, data_hex = string.Empty });
                    }

                    var outBytes = Encoding.UTF8.GetBytes(jsonBody);
                    ctx.Response.StatusCode = statusCode;
                    ctx.Response.ContentType = "application/json";
                    ctx.Response.ContentLength64 = outBytes.Length;
                    await ctx.Response.OutputStream.WriteAsync(outBytes, ct);
                    ctx.Response.Close();
                }
                catch
                {
                    try { ctx.Response.Abort(); } catch { /* Ignore */ }
                }
            }, ct);
        }
    }

    private static async Task<int> RunSelfTestAsync()
    {
        // 1. Verify VirtualUiSession serialization & event dispatch
        var clicked = false;
        var label = new UiLabel { Text = "Initial" };
        var button = new UiButton
        {
            Text = "Ping",
            OnClick = () =>
            {
                clicked = true;
                label.Text = "Clicked";
                return Task.CompletedTask;
            },
        };
        var root = new UiStack();
        root.Children.Add(label);
        root.Children.Add(button);

        var session = new VirtualUiSession(root);
        var treeJson = session.SerializeUiTreeMessage();
        using var doc = JsonDocument.Parse(treeJson);
        if (doc.RootElement.GetProperty("type").GetString() != "ui_tree")
        {
            throw new InvalidOperationException("Expected type=ui_tree");
        }

        var btnId = button.Id;
        var evtJson = JsonSerializer.Serialize(new { type = "event", node_id = btnId, @event = "click" });
        var handled = await session.DispatchBrowserEventAsync(evtJson);
        if (!handled || !clicked || label.Text != "Clicked")
        {
            throw new InvalidOperationException("Expected button click dispatch to mutate label");
        }

        // 1b. Verify new Virtual DOM controls (toolbar, slider, expander, badge, horizontal stack, tooltip)
        double sliderValue = 0;
        var toolbar = new UiToolbar();
        var badge = new UiBadge { Text = "Ready", Value = "ok", Tooltip = "Healthy badge" };
        var slider = new UiSlider
        {
            Text = "Level",
            Min = 0,
            Max = 100,
            Step = 0.5,
            NumericValue = 10,
            Tooltip = "Dim level",
            OnValueChanged = v =>
            {
                sliderValue = v;
                return Task.CompletedTask;
            },
        };
        var expander = new UiExpander { Text = "Advanced", Collapsed = false };
        var hStack = new UiStack { Orientation = "horizontal" };
        toolbar.Children.Add(badge);
        expander.Children.Add(slider);
        hStack.Children.Add(toolbar);
        hStack.Children.Add(expander);

        var ui2Session = new VirtualUiSession(hStack);
        var tree2Json = ui2Session.SerializeUiTreeMessage();
        using (var doc2 = JsonDocument.Parse(tree2Json))
        {
            var rootNode = doc2.RootElement.GetProperty("root");
            if (rootNode.GetProperty("orientation").GetString() != "horizontal")
            {
                throw new InvalidOperationException("Expected horizontal orientation on UiStack");
            }
            var tbNode = rootNode.GetProperty("children")[0];
            var badgeNode = tbNode.GetProperty("children")[0];
            if (tbNode.GetProperty("kind").GetString() != "toolbar" ||
                badgeNode.GetProperty("kind").GetString() != "badge" ||
                badgeNode.GetProperty("tooltip").GetString() != "Healthy badge")
            {
                throw new InvalidOperationException("Expected toolbar + badge with tooltip");
            }
        }

        var sliderEvt = JsonSerializer.Serialize(new { type = "event", node_id = slider.Id, @event = "change", value = 42.5 });
        if (!await ui2Session.DispatchBrowserEventAsync(sliderEvt) || Math.Abs(sliderValue - 42.5) > 0.001)
        {
            throw new InvalidOperationException("Expected UiSlider numeric change dispatch");
        }
        var expEvt = JsonSerializer.Serialize(new { type = "event", node_id = expander.Id, @event = "toggle", value = true });
        if (!await ui2Session.DispatchBrowserEventAsync(expEvt) || !expander.Collapsed)
        {
            throw new InvalidOperationException("Expected UiExpander toggle dispatch");
        }

        // 2. Verify WPF/WinForms control shims project cleanly
        var wpfCtrl = new Wkx.UiShim.Wpf.UserControl();
        var stack = new Wkx.UiShim.Wpf.StackPanel();
        stack.AddChild(new Wkx.UiShim.Wpf.TextBlock { Text = "WPF Shimmed" });
        wpfCtrl.Content = stack;
        if (wpfCtrl.AsVirtualControl().ToUiNode().Children?[0].Children?[0].Text != "WPF Shimmed")
        {
            throw new InvalidOperationException("WPF shim projection mismatch");
        }

        // 3. Verify DcaPackageLoader on a synthetic .etsapp ZIP
        using var ms = new MemoryStream();
        using (var zip = new ZipArchive(ms, ZipArchiveMode.Create, leaveOpen: true))
        {
            var entry = zip.CreateEntry("AddInManifest.xml");
            using (var writer = new StreamWriter(entry.Open(), Encoding.UTF8))
            {
                writer.Write("""
                    <?xml version="1.0" encoding="utf-8"?>
                    <Knxapp AppId="M-SELF-TEST" AddInAssembly="Wkx.UiShim.dll">
                      <DisplayNames><DisplayName LanguageId="en-US" Name="Self Test DCA" /></DisplayNames>
                    </Knxapp>
                    """);
            }
            var dummyAsmEntry = zip.CreateEntry("Wkx.UiShim.dll");
            using (var asmStream = dummyAsmEntry.Open())
            using (var srcStream = File.OpenRead(typeof(UiControl).Assembly.Location))
            {
                srcStream.CopyTo(asmStream);
            }
            var assetEntry = zip.CreateEntry("images/icon.txt");
            using var assetWriter = new StreamWriter(assetEntry.Open(), Encoding.UTF8);
            assetWriter.Write("ok-icon");
        }
        var cwdBeforeLoad = Environment.CurrentDirectory;
        using (var report = DcaPackageLoader.LoadAndInspect(ms.ToArray()))
        {
            if (report.AppId != "M-SELF-TEST" || report.DisplayName != "Self Test DCA")
            {
                throw new InvalidOperationException("Unexpected manifest parsed in self-test");
            }
            if (!OperatingSystem.IsWindows())
            {
                var relPath = @"images\icon.txt";
                var ets5Path = @"C:\ProgramData\KNX\ETS5\Apps\AddIns\M-SELF-TEST\images\icon.txt";
                if (!File.Exists(relPath) || File.ReadAllText(relPath) != "ok-icon" ||
                    !File.Exists(ets5Path) || File.ReadAllText(ets5Path) != "ok-icon")
                {
                    throw new InvalidOperationException("Windows-path symlink mirror self-test failed");
                }
            }
        }
        if (Environment.CurrentDirectory != cwdBeforeLoad)
        {
            throw new InvalidOperationException("DcaInspectionReport.Dispose did not restore Environment.CurrentDirectory");
        }

        // 4. Verify all 10 clean-room host shim assemblies are deployed in shims/ and loadable
        var shimsDir = Path.Combine(AppContext.BaseDirectory, "shims");
        string[] expectedShims =
        [
            "System.AddIn.dll",
            "System.Configuration.ConfigurationManager.dll",
            "WindowsBase.dll",
            "System.Xaml.dll",
            "PresentationCore.dll",
            "PresentationFramework.dll",
            "System.Windows.Forms.dll",
            "Knx.Ets.Common.Types.dll",
            "Knx.Ets.Sdk.dll",
            "Knx.Ets.Sdk.AddIns.AddInViews.dll",
        ];
        foreach (var shimFile in expectedShims)
        {
            var fullPath = Path.Combine(shimsDir, shimFile);
            if (!File.Exists(fullPath))
            {
                throw new InvalidOperationException($"Missing shim assembly: {fullPath}");
            }
        }

        var probeAlc = new CollectibleDcaLoadContext(shimsDir, shimsDir);
        try
        {
            var wb = probeAlc.LoadFromAssemblyName(new System.Reflection.AssemblyName("WindowsBase"));
            if (wb.GetType("System.Windows.DependencyObject") is null ||
                wb.GetType("System.Windows.Markup.InternalTypeHelper") is null)
            {
                throw new InvalidOperationException("WindowsBase shim missing DependencyObject or InternalTypeHelper");
            }
            var pf = probeAlc.LoadFromAssemblyName(new System.Reflection.AssemblyName("PresentationFramework"));
            if (pf.GetType("System.Windows.Controls.UserControl") is null)
            {
                throw new InvalidOperationException("PresentationFramework shim missing UserControl");
            }
            var wf = probeAlc.LoadFromAssemblyName(new System.Reflection.AssemblyName("System.Windows.Forms"));
            if (wf.GetType("System.Windows.Forms.MessageBox") is null ||
                wf.GetType("System.Windows.Forms.OpenFileDialog") is null ||
                wf.GetType("System.Windows.Forms.FolderBrowserDialog") is null)
            {
                throw new InvalidOperationException("System.Windows.Forms shim missing MessageBox or OpenFileDialog");
            }

            // 4b. Verify PresentationCore pack:// URI scheme + BitmapImage/PngBitmapEncoder pixel decoding
            var pc = probeAlc.LoadFromAssemblyName(new System.Reflection.AssemblyName("PresentationCore"));
            var bmpType = pc.GetType("System.Windows.Media.Imaging.BitmapImage");
            var wbType = pc.GetType("System.Windows.Media.Imaging.WriteableBitmap");
            var pxFmtType = pc.GetType("System.Windows.Media.PixelFormats");
            if (bmpType is null || wbType is null || pxFmtType is null)
            {
                throw new InvalidOperationException("PresentationCore shim missing imaging types");
            }
            var bmpInst = Activator.CreateInstance(bmpType);
            var packUri = new Uri("pack://application:,,,/SampleApp;component/Resources/icon.bmp", UriKind.Absolute);
            bmpType.GetMethod("BeginInit")?.Invoke(bmpInst, null);
            bmpType.GetProperty("UriSource")?.SetValue(bmpInst, packUri);
            bmpType.GetMethod("EndInit")?.Invoke(bmpInst, null);

            var wbInst = Activator.CreateInstance(wbType, 2, 2, 96.0, 96.0);
            var bmpEncType = pc.GetType("System.Windows.Media.Imaging.BmpBitmapEncoder");
            var pngEncType = pc.GetType("System.Windows.Media.Imaging.PngBitmapEncoder");
            var frameType = pc.GetType("System.Windows.Media.Imaging.BitmapFrame");
            var createFrame = frameType?.GetMethod("Create", [pc.GetType("System.Windows.Media.Imaging.BitmapSource")!]);
            if (wbInst is null || bmpEncType is null || pngEncType is null || createFrame is null)
            {
                throw new InvalidOperationException("Imaging codec round-trip setup failed");
            }
            using var encMs = new MemoryStream();
            var pngEnc = Activator.CreateInstance(pngEncType);
            var frame = createFrame.Invoke(null, [wbInst]);
            var framesList = pngEncType.GetProperty("Frames")?.GetValue(pngEnc) as System.Collections.IList;
            framesList?.Add(frame);
            pngEncType.GetMethod("Save")?.Invoke(pngEnc, [encMs]);
            if (encMs.Length < 20)
            {
                throw new InvalidOperationException("PngBitmapEncoder failed to produce PNG payload");
            }

            var sdkProbe = probeAlc.LoadFromAssemblyName(new System.Reflection.AssemblyName("Knx.Ets.Sdk"));
            var unionMemType = sdkProbe.GetType("Knx.Ets.Sdk.Product.UnionMemoryParameter");
            var pirProbeType = sdkProbe.GetType("Knx.Ets.Sdk.Project.ParameterInstanceRef");
            if (sdkProbe.GetType("Knx.Ets.Sdk.Product.MemoryParameter") is null ||
                unionMemType is null ||
                pirProbeType is null ||
                sdkProbe.GetType("Knx.Ets.Sdk.RefCollection") is null)
            {
                throw new InvalidOperationException("Knx.Ets.Sdk shim missing MemoryParameter, UnionMemoryParameter, ParameterInstanceRef, or RefCollection");
            }
            var unionInst = Activator.CreateInstance(unionMemType);
            unionMemType.GetProperty("Offset")?.SetValue(unionInst, 24u);
            unionMemType.GetProperty("UnionOffset")?.SetValue(unionInst, 12u);
            if ((uint?)unionMemType.GetProperty("Offset")?.GetValue(unionInst) != 24u ||
                (uint?)unionMemType.GetProperty("UnionOffset")?.GetValue(unionInst) != 12u)
            {
                throw new InvalidOperationException("UnionMemoryParameter Offset/UnionOffset property check failed");
            }
            var coirType = sdkProbe.GetType("Knx.Ets.Sdk.Project.ComObjectInstanceRef")
                ?? throw new InvalidOperationException("Missing ComObjectInstanceRef");
            var projGaType = sdkProbe.GetType("Knx.Ets.Sdk.Project.GroupAddress")
                ?? throw new InvalidOperationException("Missing Project.GroupAddress");
            var typesAsm = probeAlc.LoadFromAssemblyName(new System.Reflection.AssemblyName("Knx.Ets.Common.Types"));
            var iaShimType = typesAsm.GetType("Knx.Ets.Common.Types.IndividualAddress")
                ?? throw new InvalidOperationException("Missing Common.Types.IndividualAddress");
            var gaShimType = typesAsm.GetType("Knx.Ets.Common.Types.GroupAddress")
                ?? throw new InvalidOperationException("Missing Common.Types.GroupAddress");
            var gaStyleType = typesAsm.GetType("Knx.Ets.Common.Types.GroupAddressStyle")
                ?? throw new InvalidOperationException("Missing GroupAddressStyle");

            var iaArgs = new object?[] { "1.1.78", null };
            var iaTryParse = iaShimType.GetMethod("TryParse", [typeof(string), iaShimType.MakeByRefType()]);
            if ((bool?)iaTryParse?.Invoke(null, iaArgs) != true)
            {
                throw new InvalidOperationException("IndividualAddress.TryParse failed");
            }
            var gaParse = gaShimType.GetMethod("Parse", [typeof(string)]);
            var ga1 = gaParse?.Invoke(null, ["1/2/3"]) ?? throw new InvalidOperationException("GroupAddress 3-level Parse failed");
            var ga2 = gaParse?.Invoke(null, ["1/515"]) ?? throw new InvalidOperationException("GroupAddress 2-level Parse failed");
            var gaFree = gaParse?.Invoke(null, ["2563"]) ?? throw new InvalidOperationException("GroupAddress free Parse failed");
            var gaToStyle = gaShimType.GetMethod("ToString", [gaStyleType]);
            if (!Equals(ga1, ga2) || !Equals(ga2, gaFree) ||
                gaToStyle?.Invoke(ga1, [Enum.ToObject(gaStyleType, 1)]) as string != "1/515" ||
                gaToStyle?.Invoke(ga1, [Enum.ToObject(gaStyleType, 2)]) as string != "2563")
            {
                throw new InvalidOperationException("GroupAddress multi-level parsing/formatting check failed");
            }

            var coirInst = Activator.CreateInstance(coirType)!;
            var projGaInst = Activator.CreateInstance(projGaType)!;
            coirType.GetProperty("RefId")?.SetValue(coirInst, "CO-1");
            projGaType.GetProperty("Id")?.SetValue(projGaInst, "ga-1");
            projGaType.GetProperty("Address")?.SetValue(projGaInst, ga1);
            string? addedLink = null;
            string? removedLink = null;
            coirType.GetProperty("LinkAddedCallback")?.SetValue(coirInst, (Action<string, string>)((c, g) => addedLink = $"{c}:{g}"));
            coirType.GetProperty("LinkRemovedCallback")?.SetValue(coirInst, (Action<string, string>)((c, g) => removedLink = $"{c}:{g}"));
            coirType.GetMethod("Link")?.Invoke(coirInst, [projGaInst]);
            var linksCount = (coirType.GetProperty("Links")?.GetValue(coirInst) as System.Collections.ICollection)?.Count;
            var revCount = (projGaType.GetProperty("ComObjectInstanceRefs")?.GetValue(projGaInst) as System.Collections.ICollection)?.Count;
            if (linksCount != 1 || revCount != 1 || addedLink != "CO-1:ga-1")
            {
                throw new InvalidOperationException("ComObjectInstanceRef.Link check failed");
            }
            coirType.GetMethod("Unlink")?.Invoke(coirInst, [projGaInst]);
            if ((coirType.GetProperty("Links")?.GetValue(coirInst) as System.Collections.ICollection)?.Count != 0 ||
                (projGaType.GetProperty("ComObjectInstanceRefs")?.GetValue(projGaInst) as System.Collections.ICollection)?.Count != 0 ||
                removedLink != "CO-1:ga-1")
            {
                throw new InvalidOperationException("ComObjectInstanceRef.Unlink check failed");
            }

            // 4b2. Verify JSON-backed Microsoft.Win32.Registry shim
            var regAsm = probeAlc.LoadFromAssemblyName(new System.Reflection.AssemblyName("Microsoft.Win32.Registry"));
            var regClass = regAsm.GetType("Microsoft.Win32.Registry")
                ?? throw new InvalidOperationException("Missing Microsoft.Win32.Registry.Registry");
            var regStorageProp = regClass.GetProperty("StorageDirectory", System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Static);
            var prevRegDir = regStorageProp?.GetValue(null);
            var regTempDir = Path.Combine(Path.GetTempPath(), "wkx-reg-test-" + Guid.NewGuid().ToString("N"));
            try
            {
                regStorageProp?.SetValue(null, regTempDir);
                var hkcu = regClass.GetField("CurrentUser", System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Static)?.GetValue(null)
                    ?? throw new InvalidOperationException("Missing Registry.CurrentUser");
                var hkcuType = hkcu.GetType();
                using (var subKey = hkcuType.GetMethod("CreateSubKey", [typeof(string)])?.Invoke(hkcu, [@"Software\Wkx\TestApp"]) as IDisposable)
                {
                    if (subKey is null) throw new InvalidOperationException("CreateSubKey returned null");
                    var skType = subKey.GetType();
                    skType.GetMethod("SetValue", [typeof(string), typeof(object)])?.Invoke(subKey, ["LastBaud", 9600]);
                    var gotVal = skType.GetMethod("GetValue", [typeof(string), typeof(object)])?.Invoke(subKey, ["LastBaud", 0]);
                    if (gotVal is not int iv || iv != 9600)
                    {
                        throw new InvalidOperationException($"Registry GetValue mismatch: {gotVal}");
                    }
                }
                var subNames = hkcuType.GetMethod("OpenSubKey", [typeof(string)])?.Invoke(hkcu, [@"Software\Wkx"]) is { } parentKey
                    ? parentKey.GetType().GetMethod("GetSubKeyNames")?.Invoke(parentKey, null) as string[]
                    : null;
                if (subNames is null || !subNames.Contains("TestApp"))
                {
                    throw new InvalidOperationException("Registry GetSubKeyNames check failed");
                }
                using (var reopen = hkcuType.GetMethod("OpenSubKey", [typeof(string)])?.Invoke(hkcu, [@"Software\Wkx\TestApp"]) as IDisposable)
                {
                    reopen?.GetType().GetMethod("DeleteValue", [typeof(string)])?.Invoke(reopen, ["LastBaud"]);
                }
                hkcuType.GetMethod("DeleteSubKeyTree", [typeof(string)])?.Invoke(hkcu, [@"Software\Wkx"]);
                if (hkcuType.GetMethod("OpenSubKey", [typeof(string)])?.Invoke(hkcu, [@"Software\Wkx"]) is not null)
                {
                    throw new InvalidOperationException("Registry DeleteSubKeyTree failed");
                }
            }
            finally
            {
                regStorageProp?.SetValue(null, prevRegDir);
                if (Directory.Exists(regTempDir))
                {
                    Directory.Delete(regTempDir, recursive: true);
                }
            }
            var pirInst = Activator.CreateInstance(pirProbeType);
            string? callbackRef = null;
            string? callbackVal = null;
            pirProbeType.GetProperty("RefId")?.SetValue(pirInst, "P-1_R-1");
            pirProbeType.GetProperty("ValueChangedCallback")?.SetValue(pirInst, (Action<string, string>)((r, v) =>
            {
                callbackRef = r;
                callbackVal = v;
            }));
            pirProbeType.GetProperty("Value")?.SetValue(pirInst, "42");
            if (callbackRef != "P-1_R-1" || callbackVal != "42")
            {
                throw new InvalidOperationException("ParameterInstanceRef.ValueChangedCallback check failed");
            }

            // 4c. Verify ApplicationSettingsBase Save/Reload/Reset JSON persistence
            var cfgAsm = probeAlc.LoadFromAssemblyName(new System.Reflection.AssemblyName("System.Configuration.ConfigurationManager"));
            var appSettingsBaseType = cfgAsm.GetType("System.Configuration.ApplicationSettingsBase")
                ?? throw new InvalidOperationException("Missing ApplicationSettingsBase");
            var settingsTempDir = Path.Combine(Path.GetTempPath(), "wkx-settings-test-" + Guid.NewGuid().ToString("N"));
            var storageDirProp = appSettingsBaseType.GetProperty("StorageDirectory", System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Static);
            var prevStorageDir = storageDirProp?.GetValue(null);
            try
            {
                storageDirProp?.SetValue(null, settingsTempDir);
                var ab = System.Reflection.Emit.AssemblyBuilder.DefineDynamicAssembly(
                    new System.Reflection.AssemblyName("WkxSettingsProbeDyn"),
                    System.Reflection.Emit.AssemblyBuilderAccess.RunAndCollect);
                var mb = ab.DefineDynamicModule("Main");
                var tb = mb.DefineType("ProbeAppSettings", System.Reflection.TypeAttributes.Public | System.Reflection.TypeAttributes.Sealed, appSettingsBaseType);
                var concreteSettingsType = tb.CreateType();
                var s1 = Activator.CreateInstance(concreteSettingsType) ?? throw new InvalidOperationException("Failed to create ProbeAppSettings");
                var indexer = appSettingsBaseType.GetProperty("Item", [typeof(string)]) ?? throw new InvalidOperationException("Missing settings indexer");
                indexer.SetValue(s1, "/tmp/sample.xml", ["LastPath"]);
                appSettingsBaseType.GetMethod("Save")?.Invoke(s1, null);

                var s2 = Activator.CreateInstance(concreteSettingsType) ?? throw new InvalidOperationException("Failed to create second ProbeAppSettings");
                var loaded = indexer.GetValue(s2, ["LastPath"]) as string;
                if (loaded != "/tmp/sample.xml")
                {
                    throw new InvalidOperationException($"ApplicationSettingsBase Save/Reload check failed (got '{loaded}')");
                }
                indexer.SetValue(s2, "/tmp/unsaved.xml", ["LastPath"]);
                appSettingsBaseType.GetMethod("Reload")?.Invoke(s2, null);
                if (indexer.GetValue(s2, ["LastPath"]) as string != "/tmp/sample.xml")
                {
                    throw new InvalidOperationException("ApplicationSettingsBase Reload did not restore saved value");
                }
                appSettingsBaseType.GetMethod("Reset")?.Invoke(s2, null);
                if (indexer.GetValue(s2, ["LastPath"]) is not null)
                {
                    throw new InvalidOperationException("ApplicationSettingsBase Reset did not clear persisted value");
                }
            }
            finally
            {
                storageDirProp?.SetValue(null, prevStorageDir);
                if (Directory.Exists(settingsTempDir))
                {
                    Directory.Delete(settingsTempDir, recursive: true);
                }
            }

            // 4d. Verify live BindingOperations + INotifyPropertyChanged + TwoWay UpdateSource + MergedDictionaries
            var feType = pf.GetType("System.Windows.FrameworkElement") ?? throw new InvalidOperationException("Missing FrameworkElement");
            var bindingType = pf.GetType("System.Windows.Data.Binding") ?? throw new InvalidOperationException("Missing Binding");
            var bindingOpsType = pf.GetType("System.Windows.Data.BindingOperations") ?? throw new InvalidOperationException("Missing BindingOperations");
            var bindingModeType = pf.GetType("System.Windows.Data.BindingMode") ?? throw new InvalidOperationException("Missing BindingMode");
            var resDictType = pf.GetType("System.Windows.ResourceDictionary") ?? throw new InvalidOperationException("Missing ResourceDictionary");
            var tagDp = feType.GetField("TagProperty", System.Reflection.BindingFlags.Public | System.Reflection.BindingFlags.Static)?.GetValue(null)
                ?? throw new InvalidOperationException("Missing FrameworkElement.TagProperty");

            var boundEl = Activator.CreateInstance(feType) ?? throw new InvalidOperationException("Missing FrameworkElement instance");
            var bindVm = new SampleLiveViewModel();
            feType.GetProperty("DataContext")?.SetValue(boundEl, bindVm);
            var bindingInst = Activator.CreateInstance(bindingType, "StatusMessage") ?? throw new InvalidOperationException("Missing Binding instance");
            bindingType.GetProperty("Mode")?.SetValue(bindingInst, Enum.ToObject(bindingModeType, 0)); // TwoWay
            var expr = bindingOpsType.GetMethod("SetBinding")?.Invoke(null, [boundEl, tagDp, bindingInst])
                ?? throw new InvalidOperationException("SetBinding returned null");
            if (!Equals(feType.GetProperty("Tag")?.GetValue(boundEl), "Initial"))
            {
                throw new InvalidOperationException("BindingOperations initial target evaluation failed");
            }
            bindVm.StatusMessage = "LiveUpdated";
            if (!Equals(feType.GetProperty("Tag")?.GetValue(boundEl), "LiveUpdated"))
            {
                throw new InvalidOperationException("BindingOperations INotifyPropertyChanged target update failed");
            }
            feType.GetProperty("Tag")?.SetValue(boundEl, "FromTarget");
            expr.GetType().GetMethod("UpdateSource")?.Invoke(expr, null);
            if (bindVm.StatusMessage != "FromTarget")
            {
                throw new InvalidOperationException("BindingOperations TwoWay UpdateSource failed");
            }

            var merged = (Activator.CreateInstance(resDictType) as System.Collections.IDictionary)
                ?? throw new InvalidOperationException("Missing merged ResourceDictionary");
            merged["AccentKey"] = "Blue";
            var rootRes = (feType.GetProperty("Resources")?.GetValue(boundEl) as System.Collections.IDictionary)
                ?? throw new InvalidOperationException("Missing FrameworkElement.Resources");
            var mergedList = resDictType.GetProperty("MergedDictionaries")?.GetValue(rootRes) as System.Collections.IList;
            mergedList?.Add(merged);
            var foundRes = feType.GetMethod("TryFindResource")?.Invoke(boundEl, ["AccentKey"]);
            if (!Equals(foundRes, "Blue"))
            {
                throw new InvalidOperationException("FrameworkElement.TryFindResource MergedDictionaries lookup failed");
            }

            // 5. Verify BamlHydrator parses a synthetic [MS-BAML] stream using exact KnownTypes IDs,
            // PropertyWithExtension (0x23 StaticExtension), 0x33..0x38, ComboBoxItems, and wrapper flattening
            using var bamlMs = new MemoryStream();
            using (var bw = new BinaryWriter(bamlMs, Encoding.Unicode, leaveOpen: true))
            {
                var sig = Encoding.Unicode.GetBytes("MSBAML");
                bw.Write(sig.Length);
                bw.Write(sig);
                bw.Write(new byte[12]); // version pairs
                bw.Write((byte)0x01); bw.Write(new byte[6]); // DocumentStart
                WriteAttributeInfoRecord(bw, 1, 0, 0, "RefreshLabel");
                WriteTypeInfoRecord(bw, 2, 0, "Sample.Localization.TranslateMarkup");
                WriteAttributeInfoRecord(bw, 2, 2, 0, "Default");
                bw.Write((byte)0x03); bw.Write((short)-50); bw.Write((byte)0); // Border (empty wrapper -> flattened away)
                bw.Write((byte)0x03); bw.Write((short)-254); bw.Write((byte)0); // Grid
                bw.Write((byte)0x35); bw.Write(10); bw.Write(4); // LineNumberAndPosition (8B)
                bw.Write((byte)0x36); bw.Write(8); // LinePosition (4B)
                bw.Write((byte)0x37); bw.Write(new byte[3]); // OptimizedStaticResource (3B)
                bw.Write((byte)0x38); bw.Write((short)1); bw.Write((short)2); // PropertyWithStaticResourceId (4B)
                bw.Write((byte)0x03); bw.Write((short)-638); bw.Write((byte)0); // TextBlock
                bw.Write((byte)0x33); WriteVarStringRecord(bw, "Hello BAML"); // TextWithId (0x33)
                bw.Write((byte)0x04); // TextBlock end
                bw.Write((byte)0x03); bw.Write((short)-55); bw.Write((byte)0); // Button
                bw.Write((byte)0x23); bw.Write((short)-147); bw.Write((short)602); bw.Write((short)1); // Button_Content = StaticExtension Attr #1
                bw.Write((byte)0x04); // Button end
                bw.Write((byte)0x03); bw.Write((short)-403); bw.Write((byte)0); // MenuItem
                bw.Write((byte)0x2D); bw.Write(99); // ConnectionId 99
                bw.Write((byte)0x07); bw.Write((short)-71); // MenuItem.Header complex property start
                bw.Write((byte)0x03); bw.Write((short)2); bw.Write((byte)0); // TranslateMarkup
                bw.Write((byte)0x05); WriteVarPropertyRecord(bw, 2, "Export Config"); // Default="Export Config"
                bw.Write((byte)0x04); // TranslateMarkup end
                bw.Write((byte)0x08); // MenuItem.Header complex property end
                bw.Write((byte)0x04); // MenuItem end
                bw.Write((byte)0x03); bw.Write((short)-92); bw.Write((byte)0); // ComboBox
                bw.Write((byte)0x03); bw.Write((short)-93); bw.Write((byte)0); // ComboBoxItem
                bw.Write((byte)0x10); WriteVarStringRecord(bw, "Broadcast");
                bw.Write((byte)0x04); // ComboBoxItem end
                bw.Write((byte)0x03); bw.Write((short)-93); bw.Write((byte)0); // ComboBoxItem
                bw.Write((byte)0x10); WriteVarStringRecord(bw, "Group");
                bw.Write((byte)0x04); // ComboBoxItem end
                bw.Write((byte)0x04); // ComboBox end
                bw.Write((byte)0x04); // Grid end
                bw.Write((byte)0x04); // Border end
                bw.Write((byte)0x02); // DocumentEnd
            }
            bamlMs.Position = 0;
            var hydrator = pf.GetType("System.Windows.Markup.BamlHydrator");
            var hydrateFn = hydrator?.GetMethod("HydrateBamlStream");
            var hydratedCtrl = hydrateFn?.Invoke(null, [bamlMs, "Test"]) as UiControl;
            if (hydratedCtrl is not UiGrid || hydratedCtrl.Children.Count != 4 ||
                hydratedCtrl.Children[0].Text != "Hello BAML" ||
                hydratedCtrl.Children[1] is not UiButton { Text: "RefreshLabel" } ||
                hydratedCtrl.Children[2] is not UiButton { Text: "Export Config", ConnectionId: 99 } ||
                hydratedCtrl.Children[3] is not UiComboBox { Options: ["Broadcast", "Group"] })
            {
                throw new InvalidOperationException("BamlHydrator self-test failed");
            }
        }
        finally
        {
            probeAlc.Unload();
        }

        // 6. Verify LiveViewModelBridge (INotifyPropertyChanged + ICommand + dotted bindings)
        var liveVm = new SampleLiveViewModel();
        var vmRoot = new UiStack();
        var vmStatus = new UiLabel { BindingPath = "StatusMessage" };
        var vmBtn = new UiButton { Text = "Run", CommandPath = "RunCommand" };
        vmRoot.Children.Add(vmStatus);
        vmRoot.Children.Add(vmBtn);

        using (var vmBridge = new LiveViewModelBridge(vmRoot, liveVm, () => Task.CompletedTask))
        {
            if (vmBridge.BoundControlCount != 1 || vmBridge.BoundCommandCount != 1 || vmStatus.Text != "Initial")
            {
                throw new InvalidOperationException("LiveViewModelBridge initial binding failed");
            }
            var vmSession = new VirtualUiSession(vmRoot);
            _ = vmSession.SerializeUiTreeMessage();
            var runEvt = JsonSerializer.Serialize(new { type = "event", node_id = vmBtn.Id, @event = "click" });
            if (!await vmSession.DispatchBrowserEventAsync(runEvt) || vmStatus.Text != "Executed Run")
            {
                throw new InvalidOperationException("LiveViewModelBridge command execution did not update bound label");
            }
        }

        // 7. Verify DcaSynchronizationContext + BackgroundWorker marshaling and exception capture
        var prevCtx = SynchronizationContext.Current;
        using (var dcaSync = new DcaSynchronizationContext())
        {
            SynchronizationContext.SetSynchronizationContext(dcaSync);
            try
            {
                var ranOnDispatcher = false;
                var capturedCount = 0;
                Exception? capturedEx = null;
                var completedTcs = new TaskCompletionSource<bool>(TaskCreationOptions.RunContinuationsAsynchronously);
                dcaSync.OnUnhandledException += ex =>
                {
                    capturedEx = ex;
                    Interlocked.Increment(ref capturedCount);
                };
                using var bw = new System.ComponentModel.BackgroundWorker { WorkerReportsProgress = true };
                bw.DoWork += (_, _) =>
                {
                    bw.ReportProgress(50);
                    bw.ReportProgress(100);
                };
                bw.ProgressChanged += (_, e) =>
                {
                    if (e.ProgressPercentage == 50)
                    {
                        ranOnDispatcher = dcaSync.IsOnDispatcherThread;
                        throw new InvalidOperationException("Simulated progress error");
                    }
                };
                bw.RunWorkerCompleted += (_, _) => completedTcs.TrySetResult(true);
                bw.RunWorkerAsync();

                var finished = await Task.WhenAny(completedTcs.Task, Task.Delay(5000));
                if (finished != completedTcs.Task || !ranOnDispatcher || capturedCount != 1 || capturedEx is not InvalidOperationException)
                {
                    throw new InvalidOperationException("DcaSynchronizationContext + BackgroundWorker self-test failed");
                }
            }
            finally
            {
                SynchronizationContext.SetSynchronizationContext(prevCtx);
            }
        }

        Console.WriteLine("Wkx.DcaHost self-test passed (VirtualUiSession, Wpf/WinForms shims, DcaPackageLoader, BamlHydrator, LiveViewModelBridge, DcaSynchronizationContext, 11 host shims).");
        return 0;
    }

    private sealed class SampleRelayCommand(Action execute) : System.Windows.Input.ICommand
    {
#pragma warning disable CS0067
        public event EventHandler? CanExecuteChanged;
#pragma warning restore CS0067
        public bool CanExecute(object? parameter) => true;
        public void Execute(object? parameter) => execute();
    }

    private sealed class SampleLiveViewModel : System.ComponentModel.INotifyPropertyChanged
    {
        private string _statusMessage = "Initial";
        public event System.ComponentModel.PropertyChangedEventHandler? PropertyChanged;

        public string StatusMessage
        {
            get => _statusMessage;
            set
            {
                _statusMessage = value;
                PropertyChanged?.Invoke(this, new System.ComponentModel.PropertyChangedEventArgs(nameof(StatusMessage)));
            }
        }

        public System.Windows.Input.ICommand RunCommand { get; }

        public SampleLiveViewModel()
        {
            RunCommand = new SampleRelayCommand(() => StatusMessage = "Executed Run");
        }
    }

    private static void WriteAttributeInfoRecord(BinaryWriter bw, short attrId, short ownerTypeId, byte usage, string name)
    {
        bw.Write((byte)0x1F);
        WriteBamlVariablePayload(bw, iw =>
        {
            iw.Write(attrId);
            iw.Write(ownerTypeId);
            iw.Write(usage);
            iw.Write(name);
        });
    }

    private static void WriteTypeInfoRecord(BinaryWriter bw, short typeId, short assemblyId, string fullName)
    {
        bw.Write((byte)0x1D);
        WriteBamlVariablePayload(bw, iw =>
        {
            iw.Write(typeId);
            iw.Write(assemblyId);
            iw.Write(fullName);
        });
    }

    private static void WriteVarPropertyRecord(BinaryWriter bw, short attrId, string value)
    {
        WriteBamlVariablePayload(bw, iw =>
        {
            iw.Write(attrId);
            iw.Write(value);
        });
    }

    private static void WriteVarStringRecord(BinaryWriter bw, string value)
        => WriteBamlVariablePayload(bw, iw => iw.Write(value));

    private static void WriteBamlVariablePayload(BinaryWriter bw, Action<BinaryWriter> writeBody)
    {
        using var inner = new MemoryStream();
        using (var iw = new BinaryWriter(inner, Encoding.UTF8, leaveOpen: true))
        {
            writeBody(iw);
        }
        var payload = inner.ToArray();
        // [MS-BAML] variable record size includes the 7-bit size prefix byte(s) themselves.
        var sizeLen = payload.Length + 1 < 128 ? 1 : 2;
        bw.Write7BitEncodedInt(payload.Length + sizeLen);
        bw.Write(payload);
    }
}
