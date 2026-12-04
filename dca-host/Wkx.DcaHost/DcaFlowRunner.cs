using System.Collections;
using System.Collections.Concurrent;
using System.Linq.Expressions;
using System.Net;
using System.Net.Sockets;
using System.Reflection;
using System.Text.Json;
using System.Text.Json.Serialization;
using Wkx.EtsShim;
using Wkx.UiShim;

namespace Wkx.DcaHost;

/// <summary>
/// Generic, spec-driven DCA UI flow discovery and replay runner.
/// Inspects any loaded <c>.etsapp</c>, traverses reachable views and interactive controls,
/// records dialogs, modal windows, KNX calls, and visual state updates into JSON, and replays
/// saved flows as an automated end-to-end verification suite.
/// </summary>
internal static class DcaFlowRunner
{
    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        WriteIndented = true,
        DefaultIgnoreCondition = JsonIgnoreCondition.WhenWritingNull,
    };

    public static async Task<int> DiscoverFlowsAsync(
        string etsappPath,
        string? outPath,
        string? explicitServerUrl,
        string deviceId)
    {
        etsappPath = Path.GetFullPath(etsappPath);
        outPath = string.IsNullOrWhiteSpace(outPath) ? null : Path.GetFullPath(outPath);
        if (!File.Exists(etsappPath))
        {
            Console.Error.WriteLine($"Error: package file not found: {etsappPath}");
            return 1;
        }

        await using var harness = await DcaTestHarness.CreateAsync(etsappPath, explicitServerUrl, deviceId);
        if (harness.LoadError is not null)
        {
            Console.Error.WriteLine($"Error loading DCA: {harness.LoadError}");
            return 2;
        }

        var discoveredViews = new Dictionary<string, DcaDiscoveredView>(StringComparer.Ordinal);
        void RecordActiveViewSnapshot()
        {
            var viewObj = harness.GetActiveViewObject();
            var viewName = viewObj?.GetType().FullName ?? harness.Report.LiveRootView?.GetType().FullName ?? "Root";
            if (discoveredViews.ContainsKey(viewName)) return;

            var controls = new List<DcaControlSummary>();
            if (viewObj is not null)
            {
                foreach (var (connId, name, target) in ReadConnectedTargets(viewObj))
                {
                    controls.Add(new DcaControlSummary
                    {
                        ConnectionId = connId,
                        ControlName = name,
                        ControlType = target.GetType().Name,
                        Label = ExtractWpfLabel(target),
                        HasClickHandlers = HasClickHandlers(target),
                    });
                }
            }
            discoveredViews[viewName] = new DcaDiscoveredView
            {
                ViewType = viewName,
                Controls = controls,
            };
        }

        // Snapshot root and initial default view
        if (harness.Report.LiveRootView is { } rootObj)
        {
            var rootName = rootObj.GetType().FullName ?? "LiveRootView";
            var rootControls = ReadConnectedTargets(rootObj)
                .Select(t => new DcaControlSummary
                {
                    ConnectionId = t.ConnId,
                    ControlName = t.Name,
                    ControlType = t.Target.GetType().Name,
                    Label = ExtractWpfLabel(t.Target),
                    HasClickHandlers = HasClickHandlers(t.Target),
                })
                .ToList();
            discoveredViews[rootName] = new DcaDiscoveredView
            {
                ViewType = rootName,
                Controls = rootControls,
            };
        }
        RecordActiveViewSnapshot();

        var allTabsList = CollectAll(harness.Ui.Root).OfType<UiTabs>().ToList();
        var discoveredButtons = CollectButtonsWithTabPaths(harness.Ui.Root);
        var recordedFlows = new List<DcaFlowAction>();

        async Task NavigatePathAsync(List<DcaTabStep> steps)
        {
            foreach (var step in steps)
            {
                if (step.TabsOrdinal >= 0 && step.TabsOrdinal < allTabsList.Count)
                {
                    await harness.DispatchTabChangeAsync(allTabsList[step.TabsOrdinal], step.TabIndex);
                }
            }
        }

        async Task ExerciseButtonFlowAsync(
            UiButton btn,
            List<DcaTabStep> navSteps,
            bool testCancelBranch)
        {
            await NavigatePathAsync(navSteps);
            RecordActiveViewSnapshot();

            var beforeView = harness.GetActiveViewTypeName();
            var beforeLabels = CaptureVisualLabels(harness.Ui.Root);
            harness.ClearStepLogs();

            // First pass answers negative ("No" / "Cancel") if offered, to observe dialog/modal/file-dialog cancel behavior.
            harness.ScriptedAnswerMode = testCancelBranch ? AnswerMode.NegativeIfOffered : AnswerMode.Positive;
            harness.ScriptedOverrideAnswer = null;
            harness.ScriptedModalAction = testCancelBranch ? "cancel" : "confirm";
            harness.ScriptedFileDialogAction = testCancelBranch ? "Cancel" : "OK";
            var handled = await harness.ClickAsync(btn);
            await harness.WaitForQuiescenceAsync();
            RecordActiveViewSnapshot();

            var firstDialogs = harness.DrainDialogs();
            var firstFileDialogs = harness.DrainFileDialogs();
            var firstModals = harness.DrainModals();
            var firstKnx = harness.DrainShimCalls();
            var firstToasts = harness.DrainToasts();
            var firstFces = harness.DrainStepExceptions();
            var afterView = harness.GetActiveViewTypeName();
            var visualChanges = DiffVisualLabels(beforeLabels, CaptureVisualLabels(harness.Ui.Root));

            var offeredMsgNeg = firstDialogs.Any(d =>
                d.Buttons.Contains("No", StringComparer.OrdinalIgnoreCase) ||
                d.Buttons.Contains("Cancel", StringComparer.OrdinalIgnoreCase));
            var offeredFileNeg = firstFileDialogs.Count > 0;
            var offeredModalNeg = firstModals.Any(m => m.ButtonLabels.Count > 1);

            var primaryTabTitle = navSteps.LastOrDefault()?.TabTitle;
            var primaryTabIndex = navSteps.LastOrDefault()?.TabIndex;

            if (testCancelBranch && (offeredMsgNeg || offeredFileNeg || offeredModalNeg))
            {
                var negTag = firstDialogs.FirstOrDefault()?.ChosenResponse
                    ?? firstFileDialogs.FirstOrDefault()?.ChosenAction
                    ?? firstModals.FirstOrDefault()?.ClickedButton
                    ?? "Cancel";

                recordedFlows.Add(new DcaFlowAction
                {
                    StepName = $"{BuildButtonLabel(btn)} ({negTag})",
                    NavigatePath = [.. navSteps],
                    NavigateTabIndex = primaryTabIndex,
                    NavigateTabTitle = primaryTabTitle,
                    TargetConnectionId = btn.ConnectionId,
                    TargetControlName = btn.ControlName,
                    TargetButtonText = btn.Text,
                    DialogResponse = firstDialogs.FirstOrDefault()?.ChosenResponse,
                    ModalAction = offeredModalNeg ? "cancel" : null,
                    FileDialogAction = offeredFileNeg ? "Cancel" : null,
                    Handled = handled,
                    ExpectedViewBefore = beforeView,
                    ExpectedViewAfter = afterView,
                    DialogsTriggered = firstDialogs,
                    FileDialogsTriggered = firstFileDialogs,
                    ModalWindowsOpened = firstModals,
                    KnxBusCalls = firstKnx,
                    Toasts = firstToasts,
                    VisualChanges = visualChanges,
                    Exceptions = firstFces,
                });

                // Second pass confirms positively ("Yes" / "OK" / modal confirm button)
                await NavigatePathAsync(navSteps);
                var beforePosView = harness.GetActiveViewTypeName();
                var beforePosLabels = CaptureVisualLabels(harness.Ui.Root);
                harness.ClearStepLogs();
                harness.ScriptedAnswerMode = AnswerMode.Positive;
                harness.ScriptedOverrideAnswer = null;
                harness.ScriptedModalAction = "confirm";
                harness.ScriptedFileDialogAction = "OK";
                var handledPos = await harness.ClickAsync(btn);
                await harness.WaitForQuiescenceAsync();
                RecordActiveViewSnapshot();

                var posDialogs = harness.DrainDialogs();
                var posFileDialogs = harness.DrainFileDialogs();
                var posModals = harness.DrainModals();
                var posTag = posDialogs.FirstOrDefault()?.ChosenResponse
                    ?? posFileDialogs.FirstOrDefault()?.ChosenAction
                    ?? posModals.FirstOrDefault()?.ClickedButton
                    ?? "OK";

                recordedFlows.Add(new DcaFlowAction
                {
                    StepName = $"{BuildButtonLabel(btn)} ({posTag})",
                    NavigatePath = [.. navSteps],
                    NavigateTabIndex = primaryTabIndex,
                    NavigateTabTitle = primaryTabTitle,
                    TargetConnectionId = btn.ConnectionId,
                    TargetControlName = btn.ControlName,
                    TargetButtonText = btn.Text,
                    DialogResponse = posDialogs.FirstOrDefault()?.ChosenResponse,
                    ModalAction = posModals.Count > 0 ? "confirm" : null,
                    FileDialogAction = posFileDialogs.Count > 0 ? "OK" : null,
                    Handled = handledPos,
                    ExpectedViewBefore = beforePosView,
                    ExpectedViewAfter = harness.GetActiveViewTypeName(),
                    DialogsTriggered = posDialogs,
                    FileDialogsTriggered = posFileDialogs,
                    ModalWindowsOpened = posModals,
                    KnxBusCalls = harness.DrainShimCalls(),
                    Toasts = harness.DrainToasts(),
                    VisualChanges = DiffVisualLabels(beforePosLabels, CaptureVisualLabels(harness.Ui.Root)),
                    Exceptions = harness.DrainStepExceptions(),
                });
            }
            else
            {
                recordedFlows.Add(new DcaFlowAction
                {
                    StepName = BuildButtonLabel(btn),
                    NavigatePath = [.. navSteps],
                    NavigateTabIndex = primaryTabIndex,
                    NavigateTabTitle = primaryTabTitle,
                    TargetConnectionId = btn.ConnectionId,
                    TargetControlName = btn.ControlName,
                    TargetButtonText = btn.Text,
                    DialogResponse = firstDialogs.FirstOrDefault()?.ChosenResponse,
                    ModalAction = firstModals.Count > 0 ? (testCancelBranch ? "cancel" : "confirm") : null,
                    FileDialogAction = firstFileDialogs.FirstOrDefault()?.ChosenAction,
                    Handled = handled,
                    ExpectedViewBefore = beforeView,
                    ExpectedViewAfter = afterView,
                    DialogsTriggered = firstDialogs,
                    FileDialogsTriggered = firstFileDialogs,
                    ModalWindowsOpened = firstModals,
                    KnxBusCalls = firstKnx,
                    Toasts = firstToasts,
                    VisualChanges = visualChanges,
                    Exceptions = firstFces,
                });
            }
        }

        foreach (var (btn, navPath) in discoveredButtons)
        {
            await ExerciseButtonFlowAsync(btn, navPath, testCancelBranch: true);
        }

        var spec = new DcaFlowSpec
        {
            AppId = harness.Report.AppId,
            DisplayName = harness.Report.DisplayName,
            AssemblyName = harness.Report.AssemblyName,
            GeneratedAtUtc = DateTime.UtcNow.ToString("O"),
            HydratedBamlViews = [.. harness.Report.HydratedBamlViews],
            DiscoveredViews = [.. discoveredViews.Values],
            NativeErrors = [.. harness.NativeErrors],
            FirstChanceExceptions = [.. harness.AllExceptions],
            Flows = recordedFlows,
        };

        var json = JsonSerializer.Serialize(spec, JsonOptions);
        if (!string.IsNullOrWhiteSpace(outPath))
        {
            var dir = Path.GetDirectoryName(Path.GetFullPath(outPath));
            if (!string.IsNullOrEmpty(dir)) Directory.CreateDirectory(dir);
            await File.WriteAllTextAsync(outPath, json + Environment.NewLine);
            Console.WriteLine($"Discovered {spec.DiscoveredViews.Count} view(s) and {spec.Flows.Count} flow(s) -> {outPath}");
        }
        else
        {
            Console.WriteLine(json);
        }

        return harness.AllExceptions.Count == 0 && harness.NativeErrors.Count == 0 ? 0 : 2;
    }

    public static async Task<int> RunFlowsAsync(
        string etsappPath,
        string flowsPath,
        string? explicitServerUrl,
        string deviceId)
    {
        etsappPath = Path.GetFullPath(etsappPath);
        flowsPath = Path.GetFullPath(flowsPath);
        if (!File.Exists(etsappPath))
        {
            Console.Error.WriteLine($"Error: package file not found: {etsappPath}");
            return 1;
        }
        if (!File.Exists(flowsPath))
        {
            Console.Error.WriteLine($"Error: flows file not found: {flowsPath}");
            return 1;
        }

        var rawJson = await File.ReadAllTextAsync(flowsPath);
        var spec = JsonSerializer.Deserialize<DcaFlowSpec>(rawJson, JsonOptions);
        if (spec is null || spec.Flows.Count == 0)
        {
            Console.Error.WriteLine($"Error: flows file '{flowsPath}' contains no flows.");
            return 1;
        }

        await using var harness = await DcaTestHarness.CreateAsync(etsappPath, explicitServerUrl, deviceId);
        if (harness.LoadError is not null)
        {
            Console.Error.WriteLine($"Error loading DCA: {harness.LoadError}");
            return 2;
        }

        var allTabsList = CollectAll(harness.Ui.Root).OfType<UiTabs>().ToList();
        var discoveredButtons = CollectButtonsWithTabPaths(harness.Ui.Root);
        var stepResults = new List<DcaFlowStepRunResult>();

        foreach (var flow in spec.Flows)
        {
            var failures = new List<string>();
            if (flow.NavigatePath.Count > 0)
            {
                foreach (var step in flow.NavigatePath)
                {
                    if (step.TabsOrdinal >= 0 && step.TabsOrdinal < allTabsList.Count)
                    {
                        await harness.DispatchTabChangeAsync(allTabsList[step.TabsOrdinal], step.TabIndex);
                    }
                }
            }
            else if (flow.NavigateTabIndex is int navIdx && allTabsList.Count > 0 &&
                     navIdx >= 0 && navIdx < allTabsList[0].Children.Count)
            {
                await harness.DispatchTabChangeAsync(allTabsList[0], navIdx);
            }

            var targetBtn = FindMatchingButton(discoveredButtons, flow);
            if (targetBtn is null)
            {
                failures.Add($"Button not found (connId={flow.TargetConnectionId}, name='{flow.TargetControlName}', text='{flow.TargetButtonText}')");
                stepResults.Add(new DcaFlowStepRunResult
                {
                    StepName = flow.StepName,
                    Passed = false,
                    Failures = failures,
                });
                continue;
            }

            harness.ClearStepLogs();
            harness.ScriptedOverrideAnswer = flow.DialogResponse;
            harness.ScriptedModalAction = flow.ModalAction;
            harness.ScriptedFileDialogAction = flow.FileDialogAction;
            harness.ScriptedAnswerMode = string.Equals(flow.ModalAction, "cancel", StringComparison.OrdinalIgnoreCase)
                || string.Equals(flow.FileDialogAction, "Cancel", StringComparison.OrdinalIgnoreCase)
                ? AnswerMode.NegativeIfOffered
                : AnswerMode.Positive;

            var handled = await harness.ClickAsync(targetBtn);
            await harness.WaitForQuiescenceAsync();

            var actualDialogs = harness.DrainDialogs();
            var actualFileDialogs = harness.DrainFileDialogs();
            var actualModals = harness.DrainModals();
            var actualExceptions = harness.DrainStepExceptions();
            var actualView = harness.GetActiveViewTypeName();

            if (!handled)
            {
                failures.Add("Click returned handled=false");
            }
            if (flow.DialogsTriggered.Count > 0 && actualDialogs.Count == 0)
            {
                failures.Add($"Expected {flow.DialogsTriggered.Count} dialog(s), got 0");
            }
            if (flow.FileDialogsTriggered.Count > 0 && actualFileDialogs.Count == 0)
            {
                failures.Add($"Expected {flow.FileDialogsTriggered.Count} file dialog(s), got 0");
            }
            if (flow.ModalWindowsOpened.Count > 0 && actualModals.Count == 0)
            {
                failures.Add($"Expected {flow.ModalWindowsOpened.Count} modal window(s), got 0");
            }
            if (!string.IsNullOrWhiteSpace(flow.ExpectedViewAfter) &&
                !string.Equals(flow.ExpectedViewAfter, actualView, StringComparison.Ordinal))
            {
                failures.Add($"Expected view '{flow.ExpectedViewAfter}', got '{actualView}'");
            }
            if (actualExceptions.Count > 0)
            {
                failures.AddRange(actualExceptions);
            }

            stepResults.Add(new DcaFlowStepRunResult
            {
                StepName = flow.StepName,
                Handled = handled,
                ActualView = actualView,
                DialogCount = actualDialogs.Count,
                FileDialogCount = actualFileDialogs.Count,
                ModalCount = actualModals.Count,
                KnxCallCount = harness.DrainShimCalls().Count,
                Passed = failures.Count == 0,
                Failures = failures,
            });
        }

        var passedCount = stepResults.Count(r => r.Passed);
        var failedCount = stepResults.Count - passedCount;
        var passed = failedCount == 0 && harness.NativeErrors.Count == 0 && harness.AllExceptions.Count == 0;

        var report = new DcaFlowRunReport
        {
            AppId = harness.Report.AppId,
            FlowsFile = flowsPath,
            TotalFlows = stepResults.Count,
            PassedFlows = passedCount,
            FailedFlows = failedCount,
            NativeErrors = [.. harness.NativeErrors],
            FirstChanceExceptions = [.. harness.AllExceptions],
            Passed = passed,
            Results = stepResults,
        };

        Console.WriteLine(JsonSerializer.Serialize(report, JsonOptions));
        return passed ? 0 : 2;
    }

    private static List<(UiButton Button, List<DcaTabStep> Path)> CollectButtonsWithTabPaths(UiControl root)
    {
        var tabsList = CollectAll(root).OfType<UiTabs>().ToList();
        var tabsOrdinalByRef = new Dictionary<UiTabs, int>(ReferenceEqualityComparer.Instance);
        for (var i = 0; i < tabsList.Count; i++)
        {
            tabsOrdinalByRef[tabsList[i]] = i;
        }

        var result = new List<(UiButton, List<DcaTabStep>)>();
        void Walk(UiControl node, List<DcaTabStep> currentPath)
        {
            if (node is UiTabs tabs && tabsOrdinalByRef.TryGetValue(tabs, out var ord))
            {
                for (var i = 0; i < tabs.Children.Count; i++)
                {
                    var page = tabs.Children[i];
                    var nextPath = new List<DcaTabStep>(currentPath)
                    {
                        new() { TabsOrdinal = ord, TabIndex = i, TabTitle = page.Text },
                    };
                    Walk(page, nextPath);
                }
                return;
            }
            if (node is UiButton btn)
            {
                result.Add((btn, [.. currentPath]));
            }
            foreach (var ch in node.Children)
            {
                Walk(ch, currentPath);
            }
        }
        Walk(root, []);
        return result;
    }

    private static UiButton? FindMatchingButton(
        List<(UiButton Button, List<DcaTabStep> Path)> buttonsWithPaths,
        DcaFlowAction flow)
    {
        var lastTabOrd = flow.NavigatePath.LastOrDefault()?.TabsOrdinal;
        var lastTabIdx = flow.NavigateTabIndex ?? flow.NavigatePath.LastOrDefault()?.TabIndex;

        IEnumerable<UiButton> ScopeCandidates()
        {
            if (lastTabOrd is int ord && lastTabIdx is int idx)
            {
                var scoped = buttonsWithPaths
                    .Where(x => x.Path.Any(p => p.TabsOrdinal == ord && p.TabIndex == idx))
                    .Select(x => x.Button)
                    .ToList();
                if (scoped.Count > 0) return scoped;
            }
            return buttonsWithPaths.Select(x => x.Button);
        }

        var candidates = ScopeCandidates().ToList();
        if (!string.IsNullOrWhiteSpace(flow.TargetControlName))
        {
            var byName = candidates.FirstOrDefault(b =>
                string.Equals(b.ControlName, flow.TargetControlName, StringComparison.OrdinalIgnoreCase) &&
                (string.IsNullOrWhiteSpace(flow.TargetButtonText) ||
                 string.Equals(b.Text, flow.TargetButtonText, StringComparison.OrdinalIgnoreCase)));
            if (byName is not null) return byName;
        }
        if (flow.TargetConnectionId is int cid)
        {
            var byCid = candidates.FirstOrDefault(b =>
                b.ConnectionId == cid &&
                (string.IsNullOrWhiteSpace(flow.TargetButtonText) ||
                 string.Equals(b.Text, flow.TargetButtonText, StringComparison.OrdinalIgnoreCase)));
            if (byCid is not null) return byCid;
        }
        if (!string.IsNullOrWhiteSpace(flow.TargetButtonText))
        {
            return candidates.FirstOrDefault(b =>
                string.Equals(b.Text, flow.TargetButtonText, StringComparison.OrdinalIgnoreCase));
        }
        return null;
    }

    private static string BuildButtonLabel(UiButton btn)
    {
        if (!string.IsNullOrWhiteSpace(btn.Text) &&
            !string.Equals(btn.Text, "MenuItem", StringComparison.Ordinal) &&
            !string.Equals(btn.Text, "Button", StringComparison.Ordinal))
        {
            return btn.Text;
        }
        if (!string.IsNullOrWhiteSpace(btn.ControlName)) return btn.ControlName;
        if (btn.ConnectionId is int cid) return $"{btn.Text ?? btn.Kind} #{cid}";
        return btn.Text ?? btn.Id;
    }

    private static List<UiControl> CollectAll(UiControl root)
    {
        var list = new List<UiControl>();
        var stack = new Stack<UiControl>();
        stack.Push(root);
        while (stack.Count > 0)
        {
            var cur = stack.Pop();
            list.Add(cur);
            for (var i = cur.Children.Count - 1; i >= 0; i--) stack.Push(cur.Children[i]);
        }
        return list;
    }

    private static Dictionary<string, string> CaptureVisualLabels(UiControl root)
    {
        var map = new Dictionary<string, string>(StringComparer.Ordinal);
        foreach (var ctrl in CollectAll(root))
        {
            var key = $"{ctrl.ControlName ?? ctrl.Id}:{ctrl.Kind}";
            var val = ctrl switch
            {
                UiLabel lbl => lbl.Text ?? string.Empty,
                UiProgressBar pb => $"{pb.Progress}% (indet={pb.Indeterminate})",
                UiTextBox tb => tb.Value,
                _ => null,
            };
            if (val is not null)
            {
                map[key] = val;
            }
        }
        return map;
    }

    private static List<string> DiffVisualLabels(Dictionary<string, string> before, Dictionary<string, string> after)
    {
        var changes = new List<string>();
        foreach (var (k, vAfter) in after)
        {
            before.TryGetValue(k, out var vBefore);
            if (!string.Equals(vBefore, vAfter, StringComparison.Ordinal))
            {
                changes.Add($"{k}: '{vBefore ?? string.Empty}' -> '{vAfter}'");
            }
        }
        return changes;
    }

    private static List<(int ConnId, string? Name, object Target)> ReadConnectedTargets(object component)
    {
        var list = new List<(int, string?, object)>();
        var raw = component.GetType()
            .GetProperty("ConnectedControls", BindingFlags.Public | BindingFlags.Instance)
            ?.GetValue(component) as IEnumerable;
        if (raw is null) return list;

        foreach (var tuple in raw)
        {
            var tt = tuple.GetType();
            var connId = tt.GetField("Item1")?.GetValue(tuple) is int id ? id : 0;
            var name = tt.GetField("Item2")?.GetValue(tuple) as string;
            var target = tt.GetField("Item3")?.GetValue(tuple);
            if (target is not null) list.Add((connId, name, target));
        }
        return list;
    }

    private static string? ExtractWpfLabel(object target)
    {
        var t = target.GetType();
        var h = t.GetProperty("Header", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target)?.ToString();
        if (!string.IsNullOrWhiteSpace(h)) return h;
        var c = t.GetProperty("Content", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target)?.ToString();
        if (!string.IsNullOrWhiteSpace(c) && !c.StartsWith("System.Windows.", StringComparison.Ordinal)) return c;
        return t.GetProperty("Text", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target)?.ToString();
    }

    private static bool HasClickHandlers(object target)
        => target.GetType().GetProperty("HasClickHandlers", BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic)?.GetValue(target) as bool? ?? false;

    private enum AnswerMode
    {
        Positive,
        NegativeIfOffered,
    }

    private sealed class DcaTestHarness : IAsyncDisposable
    {
        private readonly HttpListener? _mockListener;
        private readonly CancellationTokenSource? _mockCts;
        private readonly Task? _mockTask;
        private readonly WkxApiClient _api;
        private readonly Type? _shimTraceType;
        private readonly PropertyInfo? _shimTraceCountProp;
        private readonly object? _contentView;
        private readonly PropertyInfo? _contentProp;
        private readonly EventHandler<System.Runtime.ExceptionServices.FirstChanceExceptionEventArgs> _fceHandler;

        private readonly List<DcaDialogSpec> _stepDialogs = [];
        private readonly List<DcaFileDialogSpec> _stepFileDialogs = [];
        private readonly List<DcaModalSpec> _stepModals = [];
        private readonly List<string> _stepToasts = [];
        private readonly List<string> _stepExceptions = [];
        private readonly string _tempDialogDir = Path.Combine(Path.GetTempPath(), $"wkx-dca-flows-{Guid.NewGuid():N}");
        private readonly Dictionary<string, string> _lastSavedFilesByExt = new(StringComparer.OrdinalIgnoreCase);
        private PropertyInfo? _commonDialogHandlerProp;
        private PropertyInfo? _wfCommonDialogHandlerProp;

        public List<string> NativeErrors { get; } = [];
        public List<string> AllExceptions { get; } = [];
        public AnswerMode ScriptedAnswerMode { get; set; } = AnswerMode.Positive;
        public string? ScriptedOverrideAnswer { get; set; }
        public string? ScriptedModalAction { get; set; }
        public string? ScriptedFileDialogAction { get; set; }
        public DcaInspectionReport Report { get; }
        public VirtualUiSession Ui { get; }
        public string? LoadError { get; }

        private DcaTestHarness(
            HttpListener? mockListener,
            CancellationTokenSource? mockCts,
            Task? mockTask,
            WkxApiClient api,
            DcaInspectionReport report,
            VirtualUiSession ui,
            EventHandler<System.Runtime.ExceptionServices.FirstChanceExceptionEventArgs> fceHandler,
            string? loadError)
        {
            _mockListener = mockListener;
            _mockCts = mockCts;
            _mockTask = mockTask;
            _api = api;
            Report = report;
            Ui = ui;
            _fceHandler = fceHandler;
            LoadError = loadError;

            var sdkAsm = report.LoadContext?.Assemblies.FirstOrDefault(a => a.GetName().Name == "Knx.Ets.Sdk");
            _shimTraceType = sdkAsm?.GetType("Knx.Ets.Sdk.ShimTrace");
            _shimTraceCountProp = _shimTraceType?.GetProperty("Count", BindingFlags.Public | BindingFlags.Static);
            _shimTraceType?.GetMethod("Clear")?.Invoke(null, null);
            _shimTraceType?.GetProperty("Enabled")?.SetValue(null, true);

            if (report.LiveRootView is not null)
            {
                var rootTargets = ReadConnectedTargets(report.LiveRootView);
                _contentView = rootTargets
                    .Select(t => t.Target)
                    .FirstOrDefault(t => string.Equals(t.GetType().Name, "ScrollViewer", StringComparison.Ordinal))
                    ?? rootTargets.Select(t => t.Target).FirstOrDefault(t => t.GetType().GetProperty("Content") is not null);
                _contentProp = _contentView?.GetType().GetProperty("Content", BindingFlags.Public | BindingFlags.Instance);
            }
        }

        public static async Task<DcaTestHarness> CreateAsync(string etsappPath, string? explicitServerUrl, string deviceId)
        {
            HttpListener? mockListener = null;
            CancellationTokenSource? mockCts = null;
            Task? mockTask = null;
            string effectiveUrl;
            var blobs = new ConcurrentDictionary<string, byte[]>(StringComparer.OrdinalIgnoreCase);

            if (!string.IsNullOrWhiteSpace(explicitServerUrl))
            {
                effectiveUrl = explicitServerUrl;
            }
            else
            {
                var probe = new TcpListener(IPAddress.Loopback, 0);
                probe.Start();
                var port = ((IPEndPoint)probe.LocalEndpoint).Port;
                probe.Stop();

                effectiveUrl = $"http://127.0.0.1:{port}";
                mockListener = new HttpListener();
                mockListener.Prefixes.Add($"{effectiveUrl}/");
                mockListener.Start();
                mockCts = new CancellationTokenSource();
                mockTask = Task.Run(() => Program.ServeMockWkxServerAsync(mockListener, deviceId, blobs, mockCts.Token));
            }

            var api = new WkxApiClient(effectiveUrl);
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
            catch
            {
                // Keep harness usable even if metadata endpoint fails
            }

            DcaTestHarness? holder = null;
            var allExceptions = new List<string>();
            EventHandler<System.Runtime.ExceptionServices.FirstChanceExceptionEventArgs> fceHandler = (_, args) =>
            {
                var e = args.Exception;
                var frames = e.StackTrace?.Split('\n', StringSplitOptions.RemoveEmptyEntries).Select(f => f.Trim()).Take(4).ToArray();
                if (frames is null || frames.Length <= 1)
                {
                    var st = new System.Diagnostics.StackTrace(skipFrames: 1, fNeedFileInfo: false);
                    var stackText = st.ToString()
                        .Split('\n', StringSplitOptions.RemoveEmptyEntries)
                        .Select(f => f.Trim())
                        .Where(f => !f.Contains("DcaFlowRunner", StringComparison.Ordinal) &&
                                    !f.Contains("ThrowHelper", StringComparison.Ordinal))
                        .Take(4)
                        .ToArray();
                    if (stackText.Length > 0) frames = stackText;
                }
                var frame = frames is { Length: > 0 } ? string.Join(" <- ", frames) : null;
                var entry = frame is null
                    ? $"{e.GetType().Name}: {e.Message.Split('\n')[0].Trim()}"
                    : $"{e.GetType().Name}: {e.Message.Split('\n')[0].Trim()} @ {frame}";
                lock (allExceptions)
                {
                    if (!allExceptions.Contains(entry)) allExceptions.Add(entry);
                }
                if (holder is not null)
                {
                    lock (holder._stepExceptions)
                    {
                        if (!holder._stepExceptions.Contains(entry)) holder._stepExceptions.Add(entry);
                    }
                    lock (holder.AllExceptions)
                    {
                        if (!holder.AllExceptions.Contains(entry)) holder.AllExceptions.Add(entry);
                    }
                }
            };

            AppDomain.CurrentDomain.FirstChanceException += fceHandler;
            var bytes = await File.ReadAllBytesAsync(etsappPath);
            var report = DcaPackageLoader.LoadAndInspect(bytes, ctx);

            string? loadErr = report.MissingDependencies.Count > 0 || report.LoadError is not null || report.LoadedRootControl is null
                ? $"missing={report.MissingDependencies.Count}, error={report.LoadError ?? "none"}, root={report.LoadedRootControl is not null}"
                : null;

            VirtualUiSession? ui = null;
            Task OnToast(string msg, string lvl)
            {
                var line = $"[{lvl}] {msg}";
                if (holder is not null)
                {
                    lock (holder._stepToasts) holder._stepToasts.Add(line);
                    if (string.Equals(lvl, "warn", StringComparison.OrdinalIgnoreCase) ||
                        msg.Contains("Native handler", StringComparison.OrdinalIgnoreCase) ||
                        msg.Contains("Error:", StringComparison.OrdinalIgnoreCase))
                    {
                        lock (holder.NativeErrors)
                        {
                            if (!holder.NativeErrors.Contains(line)) holder.NativeErrors.Add(line);
                        }
                    }
                }
                return Task.CompletedTask;
            }

            Task<string> OnDialog(string title, string message, string[] buttons, string icon)
            {
                string answer;
                if (holder?.ScriptedOverrideAnswer is { Length: > 0 } ov && buttons.Contains(ov, StringComparer.OrdinalIgnoreCase))
                {
                    answer = ov;
                }
                else if (holder?.ScriptedAnswerMode == AnswerMode.NegativeIfOffered)
                {
                    answer = buttons.FirstOrDefault(b => b is "No" or "Cancel")
                        ?? buttons.FirstOrDefault(b => b is "Yes" or "OK")
                        ?? buttons.FirstOrDefault()
                        ?? "OK";
                }
                else
                {
                    answer = buttons.FirstOrDefault(b => b is "Yes" or "OK")
                        ?? buttons.FirstOrDefault()
                        ?? "OK";
                }

                if (holder is not null)
                {
                    lock (holder._stepDialogs)
                    {
                        holder._stepDialogs.Add(new DcaDialogSpec
                        {
                            Icon = icon,
                            Title = title,
                            Message = message,
                            Buttons = [.. buttons],
                            ChosenResponse = answer,
                        });
                    }
                }
                return Task.FromResult(answer);
            }

            void OnModalOpen(string windowId, string title, UiControl? root, Action closeAction)
            {
                var modalButtons = root is null ? [] : CollectAll(root).OfType<UiButton>().ToList();
                var btns = modalButtons.Select(b => b.Text ?? b.ControlName ?? b.Id).ToList();

                UiButton? chosenBtn = null;
                if (holder is not null && modalButtons.Count > 0)
                {
                    var wantCancel = string.Equals(holder.ScriptedModalAction, "cancel", StringComparison.OrdinalIgnoreCase)
                        || (holder.ScriptedModalAction is null && holder.ScriptedAnswerMode == AnswerMode.NegativeIfOffered);
                    chosenBtn = PickModalButton(modalButtons, wantCancel);
                }

                if (holder is not null)
                {
                    lock (holder._stepModals)
                    {
                        holder._stepModals.Add(new DcaModalSpec
                        {
                            Title = title,
                            HasRoot = root is not null,
                            ButtonLabels = btns,
                            ClickedButton = chosenBtn?.Text ?? chosenBtn?.ControlName,
                        });
                    }
                }
                _ = Task.Run(async () =>
                {
                    await Task.Delay(60);
                    if (chosenBtn?.OnClick is { } clickFn)
                    {
                        try
                        {
                            await clickFn();
                        }
                        catch (Exception ex)
                        {
                            if (holder is not null)
                            {
                                var msg = $"{ex.GetType().Name}: {ex.Message.Split('\n')[0].Trim()}";
                                lock (holder._stepExceptions)
                                {
                                    if (!holder._stepExceptions.Contains(msg)) holder._stepExceptions.Add(msg);
                                }
                                lock (holder.AllExceptions)
                                {
                                    if (!holder.AllExceptions.Contains(msg)) holder.AllExceptions.Add(msg);
                                }
                            }
                        }
                    }
                    await Task.Delay(250);
                    closeAction();
                });
            }

            if (loadErr is null)
            {
                ui = SessionRunner.BuildSessionUi(
                    report,
                    deviceInfo,
                    ctx,
                    () => Task.CompletedTask,
                    null,
                    OnToast,
                    null,
                    OnDialog,
                    OnModalOpen);
                _ = ui.SerializeUiTreeMessage();
            }
            else
            {
                ui = new VirtualUiSession(new UiPanel());
            }

            holder = new DcaTestHarness(mockListener, mockCts, mockTask, api, report, ui, fceHandler, loadErr);
            holder.HookCommonDialogHandler();
            holder.AllExceptions.AddRange(allExceptions);
            return holder;
        }

        private static UiButton? PickModalButton(List<UiButton> buttons, bool wantCancel)
        {
            static bool IsNegativeLabel(string? text)
            {
                if (string.IsNullOrWhiteSpace(text)) return false;
                var t = text.Trim();
                return t.Equals("Cancel", StringComparison.OrdinalIgnoreCase)
                    || t.Equals("No", StringComparison.OrdinalIgnoreCase)
                    || t.Equals("Close", StringComparison.OrdinalIgnoreCase)
                    || t.Equals("Abort", StringComparison.OrdinalIgnoreCase);
            }

            static bool IsPreferredPositiveLabel(string? text)
            {
                if (string.IsNullOrWhiteSpace(text)) return false;
                var t = text.Trim();
                return t.Equals("OK", StringComparison.OrdinalIgnoreCase)
                    || t.Equals("Yes", StringComparison.OrdinalIgnoreCase)
                    || t.Equals("Start", StringComparison.OrdinalIgnoreCase)
                    || t.Equals("Save", StringComparison.OrdinalIgnoreCase)
                    || t.Equals("Apply", StringComparison.OrdinalIgnoreCase)
                    || t.Equals("Continue", StringComparison.OrdinalIgnoreCase)
                    || t.Equals("Finish", StringComparison.OrdinalIgnoreCase);
            }

            var enabled = buttons.Where(b => b.Enabled).ToList();
            if (enabled.Count == 0) enabled = buttons;

            if (wantCancel)
            {
                return enabled.FirstOrDefault(b => IsNegativeLabel(b.Text ?? b.ControlName))
                    ?? (enabled.Count == 1 ? enabled[0] : null);
            }

            return enabled.FirstOrDefault(b => IsPreferredPositiveLabel(b.Text ?? b.ControlName))
                ?? enabled.FirstOrDefault(b => !IsNegativeLabel(b.Text ?? b.ControlName))
                ?? enabled.FirstOrDefault();
        }

        private void HookCommonDialogHandler()
        {
            try
            {
                var pfAsm = Report.LoadContext?.Assemblies.FirstOrDefault(a => a.GetName().Name == "PresentationFramework");
                var commonDlgType = pfAsm?.GetType("Microsoft.Win32.CommonDialog");
                var handlerProp = commonDlgType?.GetProperty("ShowDialogHandler", BindingFlags.Public | BindingFlags.Static);

                Func<object, bool?> handlerFn = dlg =>
                {
                    var dt = dlg.GetType();
                    var title = dt.GetProperty("Title", BindingFlags.Public | BindingFlags.Instance)?.GetValue(dlg) as string ?? string.Empty;
                    var filter = dt.GetProperty("Filter", BindingFlags.Public | BindingFlags.Instance)?.GetValue(dlg) as string ?? string.Empty;
                    var defaultExt = dt.GetProperty("DefaultExt", BindingFlags.Public | BindingFlags.Instance)?.GetValue(dlg) as string ?? string.Empty;
                    var isFolder = string.Equals(dt.Name, "FolderBrowserDialog", StringComparison.Ordinal);
                    var isOpen = string.Equals(dt.Name, "OpenFileDialog", StringComparison.Ordinal);

                    var action = ScriptedFileDialogAction;
                    if (string.IsNullOrWhiteSpace(action))
                    {
                        action = ScriptedAnswerMode == AnswerMode.NegativeIfOffered ? "Cancel" : "OK";
                    }

                    if (string.Equals(action, "Cancel", StringComparison.OrdinalIgnoreCase))
                    {
                        lock (_stepFileDialogs)
                        {
                            _stepFileDialogs.Add(new DcaFileDialogSpec
                            {
                                DialogType = dt.Name,
                                Title = title,
                                Filter = filter,
                                ChosenAction = "Cancel",
                            });
                        }
                        return false;
                    }

                    Directory.CreateDirectory(_tempDialogDir);
                    string selectedPath;
                    if (isFolder)
                    {
                        selectedPath = _tempDialogDir;
                        var selProp = dt.GetProperty("SelectedPath", BindingFlags.Public | BindingFlags.Instance);
                        if (selProp is { CanWrite: true }) selProp.SetValue(dlg, selectedPath);
                    }
                    else
                    {
                        var ext = ResolveDialogExtension(defaultExt, filter);
                        if (isOpen && _lastSavedFilesByExt.TryGetValue(ext, out var prevSaved) && File.Exists(prevSaved))
                        {
                            selectedPath = prevSaved;
                        }
                        else
                        {
                            selectedPath = Path.Combine(_tempDialogDir, $"dca-flow.{ext}");
                            if (isOpen && !File.Exists(selectedPath))
                            {
                                var seed = ext.ToLowerInvariant() switch
                                {
                                    "xml" => "<?xml version=\"1.0\" encoding=\"utf-8\"?><root />",
                                    "json" => "{}",
                                    "csv" => "id,name\n",
                                    "hex" => ":00000001FF\n",
                                    _ => "wkx\n",
                                };
                                File.WriteAllText(selectedPath, seed);
                            }
                            else if (!isOpen)
                            {
                                _lastSavedFilesByExt[ext] = selectedPath;
                            }
                        }

                        var fileNameProp = dt.GetProperty("FileName", BindingFlags.Public | BindingFlags.Instance);
                        if (fileNameProp is { CanWrite: true }) fileNameProp.SetValue(dlg, selectedPath);
                        var fileNamesProp = dt.GetProperty("FileNames", BindingFlags.Public | BindingFlags.Instance);
                        if (fileNamesProp is { CanWrite: true }) fileNamesProp.SetValue(dlg, new[] { selectedPath });
                    }

                    lock (_stepFileDialogs)
                    {
                        _stepFileDialogs.Add(new DcaFileDialogSpec
                        {
                            DialogType = dt.Name,
                            Title = title,
                            Filter = filter,
                            ChosenAction = "OK",
                            FilePath = selectedPath,
                        });
                    }
                    return true;
                };

                if (commonDlgType is not null && handlerProp is not null)
                {
                    var pDlg = Expression.Parameter(commonDlgType, "dlg");
                    var body = Expression.Invoke(Expression.Constant(handlerFn), Expression.Convert(pDlg, typeof(object)));
                    var delType = typeof(Func<,>).MakeGenericType(commonDlgType, typeof(bool?));
                    handlerProp.SetValue(null, Expression.Lambda(delType, body, pDlg).Compile());
                    _commonDialogHandlerProp = handlerProp;
                }

                var wfAsm = Report.LoadContext?.Assemblies.FirstOrDefault(a => a.GetName().Name == "System.Windows.Forms");
                if (wfAsm is null && Report.LoadContext is not null)
                {
                    var wfRef = Report.LoadContext.Assemblies
                        .SelectMany(a => a.GetReferencedAssemblies())
                        .FirstOrDefault(r => string.Equals(r.Name, "System.Windows.Forms", StringComparison.OrdinalIgnoreCase));
                    if (wfRef is not null)
                    {
                        wfAsm = Report.LoadContext.LoadFromAssemblyName(wfRef);
                    }
                }
                var wfDlgType = wfAsm?.GetType("System.Windows.Forms.CommonDialog");
                var wfResultType = wfAsm?.GetType("System.Windows.Forms.DialogResult");
                var wfHandlerProp = wfDlgType?.GetProperty("ShowDialogHandler", BindingFlags.Public | BindingFlags.Static);
                if (wfDlgType is not null && wfResultType is not null && wfHandlerProp is not null)
                {
                    Func<object, object> wfDispatch = dlg =>
                        Enum.ToObject(wfResultType, handlerFn(dlg) == true ? 1 : 2);
                    var pWfDlg = Expression.Parameter(wfDlgType, "dlg");
                    var bodyWf = Expression.Convert(
                        Expression.Invoke(Expression.Constant(wfDispatch), Expression.Convert(pWfDlg, typeof(object))),
                        wfResultType);
                    var delTypeWf = typeof(Func<,>).MakeGenericType(wfDlgType, wfResultType);
                    wfHandlerProp.SetValue(null, Expression.Lambda(delTypeWf, bodyWf, pWfDlg).Compile());
                    _wfCommonDialogHandlerProp = wfHandlerProp;
                }
            }
            catch
            {
                // Ignore if CommonDialog hook cannot bind across ALC
            }
        }

        private static string ResolveDialogExtension(string defaultExt, string filter)
        {
            var ext = defaultExt.Trim().TrimStart('.');
            if (!string.IsNullOrWhiteSpace(ext) && !ext.Contains('*')) return ext;

            if (!string.IsNullOrWhiteSpace(filter))
            {
                var pipeParts = filter.Split('|');
                var orderedSegments = pipeParts.Length >= 2
                    ? pipeParts.Where((_, idx) => idx % 2 == 1).Concat(pipeParts.Where((_, idx) => idx % 2 == 0))
                    : pipeParts;

                foreach (var segment in orderedSegments)
                {
                    foreach (var part in segment.Split(';'))
                    {
                        var trimmed = part.Trim();
                        var starDot = trimmed.IndexOf("*.", StringComparison.Ordinal);
                        if (starDot >= 0 && starDot + 2 < trimmed.Length)
                        {
                            var rawCandidate = trimmed[(starDot + 2)..];
                            var end = 0;
                            while (end < rawCandidate.Length && char.IsLetterOrDigit(rawCandidate[end]))
                            {
                                end++;
                            }
                            if (end > 0)
                            {
                                return rawCandidate[..end];
                            }
                        }
                    }
                }
            }
            return "dat";
        }

        public object? GetActiveViewObject()
            => _contentView is not null ? _contentProp?.GetValue(_contentView) : null;

        public string GetActiveViewTypeName()
            => GetActiveViewObject()?.GetType().FullName ?? Report.LiveRootView?.GetType().FullName ?? "none";

        public void ClearStepLogs()
        {
            lock (_stepDialogs) _stepDialogs.Clear();
            lock (_stepFileDialogs) _stepFileDialogs.Clear();
            lock (_stepModals) _stepModals.Clear();
            lock (_stepToasts) _stepToasts.Clear();
            lock (_stepExceptions) _stepExceptions.Clear();
            _shimTraceType?.GetMethod("Clear")?.Invoke(null, null);
        }

        public Task<bool> ClickAsync(UiButton btn)
        {
            var evt = JsonSerializer.Serialize(new { type = "event", node_id = btn.Id, @event = "click" });
            return Ui.DispatchBrowserEventAsync(evt);
        }

        public Task DispatchTabChangeAsync(UiTabs tabs, int index)
        {
            var evt = JsonSerializer.Serialize(new { type = "event", node_id = tabs.Id, @event = "tab_change", value = index });
            return Ui.DispatchBrowserEventAsync(evt);
        }

        public List<DcaDialogSpec> DrainDialogs()
        {
            lock (_stepDialogs) { var copy = new List<DcaDialogSpec>(_stepDialogs); _stepDialogs.Clear(); return copy; }
        }

        public List<DcaFileDialogSpec> DrainFileDialogs()
        {
            lock (_stepFileDialogs) { var copy = new List<DcaFileDialogSpec>(_stepFileDialogs); _stepFileDialogs.Clear(); return copy; }
        }

        public List<DcaModalSpec> DrainModals()
        {
            lock (_stepModals) { var copy = new List<DcaModalSpec>(_stepModals); _stepModals.Clear(); return copy; }
        }

        public List<string> DrainToasts()
        {
            lock (_stepToasts) { var copy = new List<string>(_stepToasts); _stepToasts.Clear(); return copy; }
        }

        public List<string> DrainStepExceptions()
        {
            lock (_stepExceptions) { var copy = new List<string>(_stepExceptions); _stepExceptions.Clear(); return copy; }
        }

        public List<string> DrainShimCalls()
            => _shimTraceType?.GetMethod("Drain")?.Invoke(null, null) is IEnumerable<string> list ? [.. list] : [];

        public async Task WaitForQuiescenceAsync(int quietMs = 250, int maxWaitMs = 10000)
        {
            const int pollMs = 50;
            var elapsed = 0;
            var quietElapsed = 0;
            var lastSnapshot = TakeActivitySnapshot();

            while (elapsed < maxWaitMs)
            {
                await Task.Delay(pollMs);
                elapsed += pollMs;

                var currentSnapshot = TakeActivitySnapshot();
                if (string.Equals(lastSnapshot, currentSnapshot, StringComparison.Ordinal))
                {
                    quietElapsed += pollMs;
                    if (quietElapsed >= quietMs)
                    {
                        return;
                    }
                }
                else
                {
                    lastSnapshot = currentSnapshot;
                    quietElapsed = 0;
                }
            }
        }

        private string TakeActivitySnapshot()
        {
            var shimCount = _shimTraceCountProp?.GetValue(null) is int c ? c : 0;
            int dlgCount, fileDlgCount, modalCount, toastCount, fceCount;
            lock (_stepDialogs) dlgCount = _stepDialogs.Count;
            lock (_stepFileDialogs) fileDlgCount = _stepFileDialogs.Count;
            lock (_stepModals) modalCount = _stepModals.Count;
            lock (_stepToasts) toastCount = _stepToasts.Count;
            lock (_stepExceptions) fceCount = _stepExceptions.Count;

            var labels = CaptureVisualLabels(Ui.Root);
            var view = GetActiveViewTypeName();
            return $"{shimCount}|{dlgCount}|{fileDlgCount}|{modalCount}|{toastCount}|{fceCount}|{view}|{string.Join(";", labels.Select(kv => $"{kv.Key}={kv.Value}"))}";
        }

        public async ValueTask DisposeAsync()
        {
            _commonDialogHandlerProp?.SetValue(null, null);
            _wfCommonDialogHandlerProp?.SetValue(null, null);
            AppDomain.CurrentDomain.FirstChanceException -= _fceHandler;
            _shimTraceType?.GetProperty("Enabled")?.SetValue(null, false);
            Report.Dispose();
            _api.Dispose();
            if (_mockCts is not null) _mockCts.Cancel();
            _mockListener?.Stop();
            if (_mockTask is not null)
            {
                try { await _mockTask; } catch { }
            }
            _mockListener?.Close();
            _mockCts?.Dispose();
            try
            {
                if (Directory.Exists(_tempDialogDir)) Directory.Delete(_tempDialogDir, recursive: true);
            }
            catch
            {
                // Ignore temp cleanup failures
            }
        }
    }

    private sealed class DcaFlowSpec
    {
        [JsonPropertyName("app_id")] public string AppId { get; set; } = string.Empty;
        [JsonPropertyName("display_name")] public string DisplayName { get; set; } = string.Empty;
        [JsonPropertyName("assembly_name")] public string AssemblyName { get; set; } = string.Empty;
        [JsonPropertyName("generated_at_utc")] public string GeneratedAtUtc { get; set; } = string.Empty;
        [JsonPropertyName("hydrated_baml_views")] public List<string> HydratedBamlViews { get; set; } = [];
        [JsonPropertyName("discovered_views")] public List<DcaDiscoveredView> DiscoveredViews { get; set; } = [];
        [JsonPropertyName("native_errors")] public List<string> NativeErrors { get; set; } = [];
        [JsonPropertyName("first_chance_exceptions")] public List<string> FirstChanceExceptions { get; set; } = [];
        [JsonPropertyName("flows")] public List<DcaFlowAction> Flows { get; set; } = [];
    }

    private sealed class DcaDiscoveredView
    {
        [JsonPropertyName("view_type")] public string ViewType { get; set; } = string.Empty;
        [JsonPropertyName("controls")] public List<DcaControlSummary> Controls { get; set; } = [];
    }

    private sealed class DcaControlSummary
    {
        [JsonPropertyName("connection_id")] public int ConnectionId { get; set; }
        [JsonPropertyName("control_name")] public string? ControlName { get; set; }
        [JsonPropertyName("control_type")] public string ControlType { get; set; } = string.Empty;
        [JsonPropertyName("label")] public string? Label { get; set; }
        [JsonPropertyName("has_click_handlers")] public bool HasClickHandlers { get; set; }
    }

    private sealed class DcaTabStep
    {
        [JsonPropertyName("tabs_ordinal")] public int TabsOrdinal { get; set; }
        [JsonPropertyName("tab_index")] public int TabIndex { get; set; }
        [JsonPropertyName("tab_title")] public string? TabTitle { get; set; }
    }

    private sealed class DcaFlowAction
    {
        [JsonPropertyName("step_name")] public string StepName { get; set; } = string.Empty;
        [JsonPropertyName("navigate_path")] public List<DcaTabStep> NavigatePath { get; set; } = [];
        [JsonPropertyName("navigate_tab_index")] public int? NavigateTabIndex { get; set; }
        [JsonPropertyName("navigate_tab_title")] public string? NavigateTabTitle { get; set; }
        [JsonPropertyName("target_connection_id")] public int? TargetConnectionId { get; set; }
        [JsonPropertyName("target_control_name")] public string? TargetControlName { get; set; }
        [JsonPropertyName("target_button_text")] public string? TargetButtonText { get; set; }
        [JsonPropertyName("dialog_response")] public string? DialogResponse { get; set; }
        [JsonPropertyName("modal_action")] public string? ModalAction { get; set; }
        [JsonPropertyName("file_dialog_action")] public string? FileDialogAction { get; set; }
        [JsonPropertyName("handled")] public bool Handled { get; set; }
        [JsonPropertyName("expected_view_before")] public string ExpectedViewBefore { get; set; } = string.Empty;
        [JsonPropertyName("expected_view_after")] public string ExpectedViewAfter { get; set; } = string.Empty;
        [JsonPropertyName("dialogs_triggered")] public List<DcaDialogSpec> DialogsTriggered { get; set; } = [];
        [JsonPropertyName("file_dialogs_triggered")] public List<DcaFileDialogSpec> FileDialogsTriggered { get; set; } = [];
        [JsonPropertyName("modal_windows_opened")] public List<DcaModalSpec> ModalWindowsOpened { get; set; } = [];
        [JsonPropertyName("knx_bus_calls")] public List<string> KnxBusCalls { get; set; } = [];
        [JsonPropertyName("toasts")] public List<string> Toasts { get; set; } = [];
        [JsonPropertyName("visual_changes")] public List<string> VisualChanges { get; set; } = [];
        [JsonPropertyName("exceptions")] public List<string> Exceptions { get; set; } = [];
    }

    private sealed class DcaDialogSpec
    {
        [JsonPropertyName("icon")] public string Icon { get; set; } = string.Empty;
        [JsonPropertyName("title")] public string Title { get; set; } = string.Empty;
        [JsonPropertyName("message")] public string Message { get; set; } = string.Empty;
        [JsonPropertyName("buttons")] public List<string> Buttons { get; set; } = [];
        [JsonPropertyName("chosen_response")] public string ChosenResponse { get; set; } = string.Empty;
    }

    private sealed class DcaFileDialogSpec
    {
        [JsonPropertyName("dialog_type")] public string DialogType { get; set; } = string.Empty;
        [JsonPropertyName("title")] public string Title { get; set; } = string.Empty;
        [JsonPropertyName("filter")] public string Filter { get; set; } = string.Empty;
        [JsonPropertyName("chosen_action")] public string ChosenAction { get; set; } = string.Empty;
        [JsonPropertyName("file_path")] public string? FilePath { get; set; }
    }

    private sealed class DcaModalSpec
    {
        [JsonPropertyName("title")] public string Title { get; set; } = string.Empty;
        [JsonPropertyName("has_root")] public bool HasRoot { get; set; }
        [JsonPropertyName("button_labels")] public List<string> ButtonLabels { get; set; } = [];
        [JsonPropertyName("clicked_button")] public string? ClickedButton { get; set; }
    }

    private sealed class DcaFlowStepRunResult
    {
        [JsonPropertyName("step_name")] public string StepName { get; set; } = string.Empty;
        [JsonPropertyName("handled")] public bool Handled { get; set; }
        [JsonPropertyName("actual_view")] public string ActualView { get; set; } = string.Empty;
        [JsonPropertyName("dialog_count")] public int DialogCount { get; set; }
        [JsonPropertyName("file_dialog_count")] public int FileDialogCount { get; set; }
        [JsonPropertyName("modal_count")] public int ModalCount { get; set; }
        [JsonPropertyName("knx_call_count")] public int KnxCallCount { get; set; }
        [JsonPropertyName("passed")] public bool Passed { get; set; }
        [JsonPropertyName("failures")] public List<string> Failures { get; set; } = [];
    }

    private sealed class DcaFlowRunReport
    {
        [JsonPropertyName("app_id")] public string AppId { get; set; } = string.Empty;
        [JsonPropertyName("flows_file")] public string FlowsFile { get; set; } = string.Empty;
        [JsonPropertyName("total_flows")] public int TotalFlows { get; set; }
        [JsonPropertyName("passed_flows")] public int PassedFlows { get; set; }
        [JsonPropertyName("failed_flows")] public int FailedFlows { get; set; }
        [JsonPropertyName("native_errors")] public List<string> NativeErrors { get; set; } = [];
        [JsonPropertyName("first_chance_exceptions")] public List<string> FirstChanceExceptions { get; set; } = [];
        [JsonPropertyName("passed")] public bool Passed { get; set; }
        [JsonPropertyName("results")] public List<DcaFlowStepRunResult> Results { get; set; } = [];
    }
}
