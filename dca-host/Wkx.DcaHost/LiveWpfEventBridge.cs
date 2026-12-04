using System.Collections;
using System.Linq.Expressions;
using System.Reflection;
using Wkx.UiShim;

namespace Wkx.DcaHost;

public sealed record DcaFileDialogRequest(
    string Mode,
    string Title,
    string Filter,
    string DefaultExt,
    string SuggestedFileName,
    bool AddExtension);

public sealed record DcaFileDialogResult(
    bool Accepted,
    string? FilePath,
    string? FileName);

/// <summary>
/// Bridges hydrated browser <see cref="UiButton"/> clicks and <c>MessageBox</c> calls
/// to the plugin's live connected WPF controls (<see cref="DcaInspectionReport.LiveRootView"/>
/// and its active <c>contentView.Content</c> child view) via reflection across the add-in ALC.
/// </summary>
public sealed class LiveWpfEventBridge
{
    private const BindingFlags AnyInstance =
        BindingFlags.Instance | BindingFlags.Public | BindingFlags.NonPublic;

    private readonly object _liveRootView;
    private readonly UiControl _hydratedRoot;
    private readonly Func<string, string, Task>? _sendToast;
    private readonly Func<Task> _pushUiUpdate;
    private readonly Action<string>? _log;
    private readonly Func<string, string, string[], string, Task<string>>? _showDialogAsync;
    private readonly Action<string, string, UiControl?, Action>? _onModalWindowOpen;
    private readonly Action<string>? _onModalWindowClose;
    private readonly Action? _onStateRefresh;
    private readonly Func<DcaFileDialogRequest, Task<DcaFileDialogResult>>? _showFileDialogAsync;
    private readonly Action<string, string>? _onFileSaveAccepted;
    private readonly object? _contentView;
    private readonly PropertyInfo? _contentProp;
    private object? _lastLoadedContent;
    private bool _initialized;
    private readonly object _visualSyncGate = new();
    private bool _visualSyncPending;

    private LiveWpfEventBridge(
        object liveRootView,
        UiControl hydratedRoot,
        Func<string, string, Task>? sendToast,
        Func<Task> pushUiUpdate,
        Action<string>? log,
        Func<string, string, string[], string, Task<string>>? showDialogAsync,
        Action<string, string, UiControl?, Action>? onModalWindowOpen,
        Action<string>? onModalWindowClose,
        Action? onStateRefresh,
        Func<DcaFileDialogRequest, Task<DcaFileDialogResult>>? showFileDialogAsync,
        Action<string, string>? onFileSaveAccepted)
    {
        _liveRootView = liveRootView;
        _hydratedRoot = hydratedRoot;
        _sendToast = sendToast;
        _pushUiUpdate = pushUiUpdate;
        _log = log;
        _showDialogAsync = showDialogAsync;
        _onModalWindowOpen = onModalWindowOpen;
        _onModalWindowClose = onModalWindowClose;
        _onStateRefresh = onStateRefresh;
        _showFileDialogAsync = showFileDialogAsync;
        _onFileSaveAccepted = onFileSaveAccepted;

        var targets = ReadConnectedTargets(_liveRootView);
        _contentView = targets
            .Select(t => t.Target)
            .FirstOrDefault(t => string.Equals(t.GetType().Name, "ScrollViewer", StringComparison.Ordinal))
            ?? targets
                .Select(t => t.Target)
                .FirstOrDefault(t => IsHostContentContainer(t));
        _contentProp = _contentView?.GetType().GetProperty("Content", BindingFlags.Public | BindingFlags.Instance);
    }

    private static bool IsHostContentContainer(object target)
    {
        var type = target.GetType();
        if (type.GetProperty("Content", BindingFlags.Public | BindingFlags.Instance) is null)
        {
            return false;
        }
        var baseName = type.Name;
        return baseName is "ContentControl" or "ScrollViewer" or "UserControl";
    }

    public int WiredButtonCount { get; private set; }

    public static LiveWpfEventBridge Attach(
        object liveRootView,
        UiControl hydratedRoot,
        Func<string, string, Task>? sendToast,
        Func<Task> pushUiUpdate,
        Action<string>? log = null,
        Func<string, string, string[], string, Task<string>>? showDialogAsync = null,
        Action<string, string, UiControl?, Action>? onModalWindowOpen = null,
        Action<string>? onModalWindowClose = null,
        Action? onStateRefresh = null,
        Func<DcaFileDialogRequest, Task<DcaFileDialogResult>>? showFileDialogAsync = null,
        Action<string, string>? onFileSaveAccepted = null)
    {
        var bridge = new LiveWpfEventBridge(
            liveRootView,
            hydratedRoot,
            sendToast,
            pushUiUpdate,
            log,
            showDialogAsync,
            onModalWindowOpen,
            onModalWindowClose,
            onStateRefresh,
            showFileDialogAsync,
            onFileSaveAccepted);
        bridge.Initialize();
        return bridge;
    }

    private void Initialize()
    {
        HookMessageBoxHandler();
        HookCommonDialogHandler();
        HookWindowHandlers();
        HookVisualStateChanges();

        try
        {
            _liveRootView.GetType()
                .GetMethod("RaiseLoaded", BindingFlags.Public | BindingFlags.Instance)
                ?.Invoke(_liveRootView, null);
            _log?.Invoke($"RaiseLoaded() ok on {_liveRootView.GetType().FullName}");
        }
        catch (Exception ex)
        {
            // Some dialogs expect full visual tree layout during Loaded; keep toolbar clicks usable
            var rootEx = ex is TargetInvocationException tie && tie.InnerException is not null ? tie.InnerException : ex;
            var frames = (rootEx.StackTrace ?? string.Empty)
                .Split('\n', StringSplitOptions.RemoveEmptyEntries)
                .Take(2)
                .Select(f => f.Trim());
            _log?.Invoke($"RaiseLoaded() threw {rootEx.GetType().Name}: {rootEx.Message.Split('\n')[0].Trim()} [{string.Join(" | ", frames)}]");
        }

        var rootTargets = ReadConnectedTargets(_liveRootView);

        // Ensure default content view is loaded if RaiseLoaded() left the host ContentControl empty.
        var currentActive = _contentView is not null ? _contentProp?.GetValue(_contentView) : null;
        if (currentActive is null && _contentView is not null)
        {
            var firstClickable = rootTargets
                .Select(t => t.Target)
                .FirstOrDefault(t =>
                    string.Equals(t.GetType().Name, "Button", StringComparison.Ordinal) &&
                    (t.GetType().GetProperty("HasClickHandlers", AnyInstance)?.GetValue(t) as bool? ?? false));
            if (firstClickable is not null)
            {
                try
                {
                    var clickMethod = firstClickable.GetType().GetMethod("InvokeClick", AnyInstance)
                        ?? firstClickable.GetType().GetMethod("RaiseClick", AnyInstance);
                    clickMethod?.Invoke(firstClickable, null);
                    var after = _contentProp?.GetValue(_contentView)?.GetType().FullName ?? "null";
                    _log?.Invoke($"Initialized default activeContent => {after}");
                }
                catch (Exception ex)
                {
                    var rootEx = ex is TargetInvocationException tie && tie.InnerException is not null ? tie.InnerException : ex;
                    _log?.Invoke($"Default activeContent init failed: {rootEx.GetType().Name}: {rootEx.Message.Split('\n')[0].Trim()}");
                }
            }
        }
        RaiseLoadedOnActiveContent();

        var wired = 0;
        var nestedTabButtons = new HashSet<UiButton>(ReferenceEqualityComparer.Instance);
        foreach (var tabs in CollectAllControls(_hydratedRoot).OfType<UiTabs>())
        {
            foreach (var innerBtn in CollectAllControls(tabs).OfType<UiButton>())
            {
                nestedTabButtons.Add(innerBtn);
            }
        }

        foreach (var btn in CollectAllControls(_hydratedRoot).OfType<UiButton>())
        {
            var connId = btn.ConnectionId;
            var ctrlName = btn.ControlName;
            var btnText = btn.Text;
            var preferRoot = !nestedTabButtons.Contains(btn);
            var canResolve =
                connId.HasValue ||
                !string.IsNullOrWhiteSpace(ctrlName) ||
                FindConnectedTarget(connId, ctrlName, btnText, preferRoot, requireClickHandler: true) is not null;
            if (!canResolve) continue;

            var existingOnClick = btn.OnClick;
            btn.OnClick = async () =>
            {
                if (existingOnClick is not null)
                {
                    await existingOnClick();
                }

                await InvokeLiveWpfButtonAsync(connId, ctrlName, btnText, preferRoot);
            };
            wired++;
        }

        WireWorkspaceTabSwitchSync();
        WireLiveInputSync();

        WiredButtonCount = wired;
        _onStateRefresh?.Invoke();
        SyncLiveWpfControlsToUi();
        _initialized = true;
        _log?.Invoke($"LiveWpfEventBridge attached (root={_liveRootView.GetType().FullName}, wiredButtons={WiredButtonCount})");
    }

    private void WireWorkspaceTabSwitchSync()
    {
        static bool IsDescendant(UiControl ancestor, UiControl target)
        {
            foreach (var ch in ancestor.Children)
            {
                if (ReferenceEquals(ch, target) || IsDescendant(ch, target)) return true;
            }
            return false;
        }

        foreach (var tabs in CollectAllControls(_hydratedRoot).OfType<UiTabs>().Where(t => t.Children.Count > 1))
        {
            var capturedTabs = tabs;
            var existing = capturedTabs.OnTabChanged;
            capturedTabs.OnTabChanged = async idx =>
            {
                if (existing is not null) await existing(idx);
                if (idx < 0 || idx >= capturedTabs.Children.Count) return;
                var title = capturedTabs.Children[idx].Text?.Trim();
                if (string.IsNullOrWhiteSpace(title)) return;

                var matchingNavBtn = CollectAllControls(_hydratedRoot)
                    .OfType<UiButton>()
                    .FirstOrDefault(b =>
                        !IsDescendant(capturedTabs, b) &&
                        string.Equals(b.Text?.Trim(), title, StringComparison.OrdinalIgnoreCase))
                    ?? CollectAllControls(_hydratedRoot)
                    .OfType<UiButton>()
                    .FirstOrDefault(b =>
                        !IsDescendant(capturedTabs, b) &&
                        !string.IsNullOrWhiteSpace(b.ControlName) &&
                        b.ControlName.EndsWith(title.Replace(" ", string.Empty), StringComparison.OrdinalIgnoreCase));
                if (matchingNavBtn is not null)
                {
                    await InvokeLiveWpfButtonAsync(
                        matchingNavBtn.ConnectionId,
                        matchingNavBtn.ControlName,
                        matchingNavBtn.Text,
                        preferRoot: true);
                }
            };
        }
    }

    private void WireLiveInputSync()
    {
        foreach (var ctrl in CollectAllControls(_hydratedRoot))
        {
            var ctrlName = ctrl.ControlName;
            if (string.IsNullOrWhiteSpace(ctrlName)) continue;

            switch (ctrl)
            {
                case UiComboBox cb:
                {
                    var prev = cb.OnSelectionChanged;
                    cb.OnSelectionChanged = async val =>
                    {
                        if (prev is not null) await prev(val);
                        SyncValueToLiveControl(ctrlName, cb, val);
                    };
                    break;
                }
                case UiCheckBox chk:
                {
                    var prev = chk.OnCheckedChanged;
                    chk.OnCheckedChanged = async val =>
                    {
                        if (prev is not null) await prev(val);
                        SyncCheckedToLiveControl(ctrlName, val);
                    };
                    break;
                }
                case UiTextBox tb:
                {
                    var prev = tb.OnValueChanged;
                    tb.OnValueChanged = async val =>
                    {
                        if (prev is not null) await prev(val);
                        SyncTextToLiveControl(ctrlName, val);
                    };
                    break;
                }
            }
        }
    }

    private void SyncValueToLiveControl(string ctrlName, UiComboBox cb, string val)
    {
        var target = FindConnectedTarget(cb.ConnectionId, ctrlName, cb.Text);
        if (target is null) return;
        try
        {
            var idx = cb.Options.IndexOf(val);
            var idxProp = target.GetType().GetProperty("SelectedIndex", BindingFlags.Public | BindingFlags.Instance);
            if (idxProp is { CanWrite: true } && idx >= 0)
            {
                idxProp.SetValue(target, idx);
            }
            var itemProp = target.GetType().GetProperty("SelectedItem", BindingFlags.Public | BindingFlags.Instance);
            if (itemProp is { CanRead: true } && itemProp.GetValue(target) is null && idx >= 0)
            {
                var items = target.GetType().GetProperty("Items", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target) as IList;
                if (items is not null && idx < items.Count && itemProp.CanWrite)
                {
                    itemProp.SetValue(target, items[idx]);
                }
            }
        }
        catch
        {
            // Best-effort sync to live WPF Selector
        }
    }

    private void SyncCheckedToLiveControl(string ctrlName, bool val)
    {
        var target = FindConnectedTarget(null, ctrlName, null);
        if (target is null) return;
        try
        {
            var prop = target.GetType().GetProperty("IsChecked", BindingFlags.Public | BindingFlags.Instance);
            if (prop is { CanWrite: true })
            {
                prop.SetValue(target, val);
            }
        }
        catch
        {
            // Best-effort sync to live WPF ToggleButton
        }
    }

    private void SyncTextToLiveControl(string ctrlName, string val)
    {
        var target = FindConnectedTarget(null, ctrlName, null);
        if (target is null) return;
        try
        {
            var prop = target.GetType().GetProperty("Text", BindingFlags.Public | BindingFlags.Instance);
            if (prop is { CanWrite: true })
            {
                prop.SetValue(target, val);
            }
        }
        catch
        {
            // Best-effort sync to live WPF TextBox
        }
    }

    private async Task InvokeLiveWpfButtonAsync(
        int? connectionId,
        string? controlName,
        string? buttonLabel = null,
        bool preferRoot = false)
    {
        var displayName = controlName ?? buttonLabel ?? (connectionId is int cid ? $"#{cid}" : "button");
        var activeBefore = _contentView is not null
            ? _contentProp?.GetValue(_contentView)?.GetType().FullName ?? "null"
            : "none";
        var target = FindConnectedTarget(connectionId, controlName, buttonLabel, preferRoot, requireClickHandler: true);
        if (target is null)
        {
            _log?.Invoke($"Native click '{displayName}': no connected WPF target found (activeContent={activeBefore})");
            return;
        }

        var clickMethod = target.GetType().GetMethod("InvokeClick", AnyInstance)
            ?? target.GetType().GetMethod("RaiseClick", AnyInstance);
        if (clickMethod is null)
        {
            _log?.Invoke($"Native click '{displayName}': target {target.GetType().Name} has no InvokeClick/RaiseClick");
            return;
        }

        try
        {
            clickMethod.Invoke(target, null);
            RaiseLoadedOnActiveContent();
            _onStateRefresh?.Invoke();
            SyncLiveWpfControlsToUi();
            var activeAfter = _contentView is not null
                ? _contentProp?.GetValue(_contentView)?.GetType().FullName ?? "null"
                : "none";
            _log?.Invoke($"Native click '{displayName}' ({target.GetType().Name}) -> ok (activeContent: {activeBefore} -> {activeAfter})");
            await _pushUiUpdate();
        }
        catch (Exception ex)
        {
            var rootEx = ex is TargetInvocationException tie && tie.InnerException is not null
                ? tie.InnerException
                : ex;
            var errMsg = $"{rootEx.GetType().Name}: {rootEx.Message.Split('\n')[0].Trim()}";
            _log?.Invoke($"Native click '{displayName}' failed: {errMsg}");
            if (_sendToast is not null)
            {
                await _sendToast($"Native handler '{displayName}': {errMsg}", "warn");
            }
        }
    }

    private void RaiseLoadedOnActiveContent()
    {
        var active = _contentView is not null ? _contentProp?.GetValue(_contentView) : null;
        if (active is null || ReferenceEquals(active, _lastLoadedContent))
        {
            return;
        }
        _lastLoadedContent = active;

        var activeDcProp = active.GetType().GetProperty("DataContext", BindingFlags.Public | BindingFlags.Instance);
        var rootDc = _contentView?.GetType().GetProperty("DataContext", BindingFlags.Public | BindingFlags.Instance)?.GetValue(_contentView)
            ?? _liveRootView.GetType().GetProperty("DataContext", BindingFlags.Public | BindingFlags.Instance)?.GetValue(_liveRootView);
        if (activeDcProp is { CanRead: true, CanWrite: true } && activeDcProp.GetValue(active) is null && rootDc is not null)
        {
            activeDcProp.SetValue(active, rootDc);
        }

        try
        {
            active.GetType()
                .GetMethod("RaiseLoaded", BindingFlags.Public | BindingFlags.Instance)
                ?.Invoke(active, null);
            _log?.Invoke($"RaiseLoaded() ok on {active.GetType().FullName}");
        }
        catch (Exception ex)
        {
            var rootEx = ex is TargetInvocationException tie && tie.InnerException is not null ? tie.InnerException : ex;
            var frames = (rootEx.StackTrace ?? string.Empty)
                .Split('\n', StringSplitOptions.RemoveEmptyEntries)
                .Take(2)
                .Select(f => f.Trim());
            _log?.Invoke($"RaiseLoaded() on {active.GetType().FullName} threw {rootEx.GetType().Name}: {rootEx.Message.Split('\n')[0].Trim()} [{string.Join(" | ", frames)}]");
        }

        var activeDc = (activeDcProp?.CanRead == true ? activeDcProp.GetValue(active) : null) ?? rootDc;
        var hydratedChild = active.GetType()
            .GetProperty("HydratedBamlControl", BindingFlags.Public | BindingFlags.Instance)
            ?.GetValue(active) as Wkx.UiShim.UiControl;
        if (hydratedChild is not null && activeDc is not null)
        {
            var evaluated = LiveViewModelBridge.EvaluateBindings(hydratedChild, activeDc);
            _log?.Invoke($"Evaluated {evaluated} binding(s) on {active.GetType().FullName}");
        }
    }

    private object? FindConnectedTarget(
        int? connectionId,
        string? controlName,
        string? buttonLabel = null,
        bool preferRoot = false,
        bool requireClickHandler = false)
    {
        var rootTargets = ReadConnectedTargets(_liveRootView);
        var activeContent = _contentView is not null ? _contentProp?.GetValue(_contentView) : null;
        var childTargets = activeContent is not null ? ReadConnectedTargets(activeContent) : [];
        var orderedTargetGroups = preferRoot
            ? new[] { rootTargets, childTargets }
            : new[] { childTargets, rootTargets };

        static bool HasClick(object t)
            => t.GetType().GetProperty("HasClickHandlers", AnyInstance)?.GetValue(t) as bool? ?? false;

        // 1. Exact x:Name match across ordered scopes.
        if (!string.IsNullOrWhiteSpace(controlName))
        {
            foreach (var scope in orderedTargetGroups)
            {
                foreach (var (_, name, target) in scope)
                {
                    if (string.Equals(name, controlName, StringComparison.OrdinalIgnoreCase) &&
                        (!requireClickHandler || HasClick(target)))
                    {
                        return target;
                    }
                }
            }
        }

        // 2. Exact BAML ConnectionId match in preferred scope order, guarding against non-clickable collisions.
        if (connectionId is int cid)
        {
            foreach (var scope in orderedTargetGroups)
            {
                foreach (var (tCid, name, target) in scope)
                {
                    if (tCid == cid &&
                        (string.IsNullOrWhiteSpace(controlName) ||
                         string.Equals(name, controlName, StringComparison.OrdinalIgnoreCase)) &&
                        (!requireClickHandler || HasClick(target)))
                    {
                        return target;
                    }
                }
            }
        }

        // 3. Exact WPF Header/Content match on a clickable target.
        var labelCue = !string.IsNullOrWhiteSpace(buttonLabel) ? buttonLabel : controlName;
        if (string.IsNullOrWhiteSpace(labelCue)) return null;

        static string? GetTargetLabel(object t)
        {
            var ty = t.GetType();
            var h = ty.GetProperty("Header", BindingFlags.Public | BindingFlags.Instance)?.GetValue(t)?.ToString();
            if (!string.IsNullOrWhiteSpace(h)) return h;
            var c = ty.GetProperty("Content", BindingFlags.Public | BindingFlags.Instance)?.GetValue(t)?.ToString();
            if (!string.IsNullOrWhiteSpace(c) && !c.StartsWith("System.Windows.", StringComparison.Ordinal)) return c;
            return null;
        }

        foreach (var (_, _, t) in orderedTargetGroups.SelectMany(g => g))
        {
            if (!HasClick(t)) continue;
            var lbl = GetTargetLabel(t);
            if (!string.IsNullOrWhiteSpace(lbl) &&
                string.Equals(lbl.Trim(), labelCue.Trim(), StringComparison.OrdinalIgnoreCase))
            {
                return t;
            }
        }

        return null;
    }

    private Assembly? ResolveShimAssembly(string assemblyName, string markerTypeName, string markerPropertyName)
    {
        var alc = System.Runtime.Loader.AssemblyLoadContext.GetLoadContext(_liveRootView.GetType().Assembly);
        if (alc is not null)
        {
            var loaded = alc.Assemblies.FirstOrDefault(a =>
                a.GetName().Name == assemblyName &&
                a.GetType(markerTypeName)?.GetProperty(markerPropertyName, BindingFlags.Public | BindingFlags.Static) is not null);
            if (loaded is not null) return loaded;

            var refName = _liveRootView.GetType().Assembly.GetReferencedAssemblies()
                .FirstOrDefault(r => string.Equals(r.Name, assemblyName, StringComparison.OrdinalIgnoreCase));
            if (refName is not null)
            {
                try
                {
                    var fromAlc = alc.LoadFromAssemblyName(refName);
                    if (fromAlc.GetType(markerTypeName)?.GetProperty(markerPropertyName, BindingFlags.Public | BindingFlags.Static) is not null)
                    {
                        return fromAlc;
                    }
                }
                catch
                {
                }
            }
        }

        return AppDomain.CurrentDomain.GetAssemblies()
            .LastOrDefault(a =>
                a.GetName().Name == assemblyName &&
                a.GetType(markerTypeName)?.GetProperty(markerPropertyName, BindingFlags.Public | BindingFlags.Static) is not null);
    }

    private Assembly? ResolvePresentationFrameworkAssembly()
    {
        var feBase = _liveRootView.GetType().BaseType;
        while (feBase is not null && feBase.Assembly.GetName().Name != "PresentationFramework")
        {
            feBase = feBase.BaseType;
        }
        if (feBase is not null) return feBase.Assembly;

        return ResolveShimAssembly("PresentationFramework", "System.Windows.MessageBox", "Handler");
    }

    private int DispatchMessageBox(string? text, string? caption, int btnCode, int imgCode)
    {
        _log?.Invoke($"MessageBox(btn={btnCode}, img={imgCode}, '{caption}'): {text}");
        var buttons = btnCode switch
        {
            1 => new[] { "OK", "Cancel" },
            2 => new[] { "Abort", "Retry", "Ignore" },
            3 => new[] { "Yes", "No", "Cancel" },
            4 => new[] { "Yes", "No" },
            5 => new[] { "Retry", "Cancel" },
            _ => new[] { "OK" },
        };
        var icon = imgCode switch
        {
            16 => "error",
            32 => "question",
            48 => "warning",
            64 => "info",
            _ => buttons.Length > 1 ? "question" : "info",
        };

        if (_showDialogAsync is not null)
        {
            var title = string.IsNullOrWhiteSpace(caption) ? "DCA Message" : caption;
            var chosen = _showDialogAsync(title, text ?? string.Empty, buttons, icon).GetAwaiter().GetResult();
            return chosen switch
            {
                "OK" => 1,
                "Cancel" => 2,
                "Abort" => 3,
                "Retry" => 4,
                "Ignore" => 5,
                "Yes" => 6,
                "No" => 7,
                _ => btnCode is 3 or 4 ? 7 : btnCode == 2 ? 3 : 2,
            };
        }

        var summary = string.IsNullOrWhiteSpace(caption) ? text : $"{caption}: {text}";
        if (_sendToast is not null && !string.IsNullOrWhiteSpace(summary))
        {
            _ = _sendToast(summary, icon == "error" ? "error" : "info");
        }
        return btnCode is 3 or 4 ? 6 : btnCode is 2 or 5 ? 4 : 1;
    }

    private void BindMessageBoxStaticHandler(
        Assembly? asm,
        string msgBoxTypeName,
        string btnTypeName,
        string imgTypeName,
        string resTypeName)
    {
        if (asm is null) return;
        var msgBoxType = asm.GetType(msgBoxTypeName);
        var handlerProp = msgBoxType?.GetProperty("Handler", BindingFlags.Public | BindingFlags.Static);
        var btnType = asm.GetType(btnTypeName);
        var imgType = asm.GetType(imgTypeName);
        var resType = asm.GetType(resTypeName);
        if (handlerProp is null || btnType is null || imgType is null || resType is null) return;

        var pText = Expression.Parameter(typeof(string), "text");
        var pCaption = Expression.Parameter(typeof(string), "caption");
        var pBtn = Expression.Parameter(btnType, "btn");
        var pImg = Expression.Parameter(imgType, "img");

        Func<string, string, int, int, object> dispatch = (text, caption, btnCode, imgCode)
            => Enum.ToObject(resType, DispatchMessageBox(text, caption, btnCode, imgCode));

        var callDispatch = Expression.Invoke(
            Expression.Constant(dispatch),
            pText,
            pCaption,
            Expression.Convert(pBtn, typeof(int)),
            Expression.Convert(pImg, typeof(int)));
        var castResult = Expression.Convert(callDispatch, resType);
        var delType = typeof(Func<,,,,>).MakeGenericType(typeof(string), typeof(string), btnType, imgType, resType);
        handlerProp.SetValue(null, Expression.Lambda(delType, castResult, pText, pCaption, pBtn, pImg).Compile());
    }

    private void HookMessageBoxHandler()
    {
        try
        {
            BindMessageBoxStaticHandler(
                ResolvePresentationFrameworkAssembly(),
                "System.Windows.MessageBox",
                "System.Windows.MessageBoxButton",
                "System.Windows.MessageBoxImage",
                "System.Windows.MessageBoxResult");
            BindMessageBoxStaticHandler(
                ResolveShimAssembly("System.Windows.Forms", "System.Windows.Forms.MessageBox", "Handler"),
                "System.Windows.Forms.MessageBox",
                "System.Windows.Forms.MessageBoxButtons",
                "System.Windows.Forms.MessageBoxIcon",
                "System.Windows.Forms.DialogResult");
        }
        catch
        {
            // Keep session active even if MessageBox hook cannot bind across ALC
        }
    }

    private void HookCommonDialogHandler()
    {
        if (_showFileDialogAsync is null) return;

        try
        {
            var pfAsm = ResolvePresentationFrameworkAssembly();
            var wpfDialogType = pfAsm?.GetType("Microsoft.Win32.CommonDialog");
            var wpfShowProp = wpfDialogType?.GetProperty("ShowDialogHandler", BindingFlags.Public | BindingFlags.Static);
            if (wpfDialogType is not null && wpfShowProp is not null)
            {
                Func<object, bool?> dispatch = HandleCommonDialog;
                var pDlg = Expression.Parameter(wpfDialogType, "dlg");
                var body = Expression.Invoke(Expression.Constant(dispatch), Expression.Convert(pDlg, typeof(object)));
                var delType = typeof(Func<,>).MakeGenericType(wpfDialogType, typeof(bool?));
                wpfShowProp.SetValue(null, Expression.Lambda(delType, body, pDlg).Compile());
            }

            var wfAsm = ResolveShimAssembly("System.Windows.Forms", "System.Windows.Forms.CommonDialog", "ShowDialogHandler");
            var wfDialogType = wfAsm?.GetType("System.Windows.Forms.CommonDialog");
            var wfResultType = wfAsm?.GetType("System.Windows.Forms.DialogResult");
            var wfShowProp = wfDialogType?.GetProperty("ShowDialogHandler", BindingFlags.Public | BindingFlags.Static);
            if (wfDialogType is not null && wfResultType is not null && wfShowProp is not null)
            {
                Func<object, object> dispatchWf = dlg =>
                    Enum.ToObject(wfResultType, HandleCommonDialog(dlg) == true ? 1 : 2);
                var pDlg = Expression.Parameter(wfDialogType, "dlg");
                var body = Expression.Convert(
                    Expression.Invoke(Expression.Constant(dispatchWf), Expression.Convert(pDlg, typeof(object))),
                    wfResultType);
                var delType = typeof(Func<,>).MakeGenericType(wfDialogType, wfResultType);
                wfShowProp.SetValue(null, Expression.Lambda(delType, body, pDlg).Compile());
            }
        }
        catch
        {
            // Keep session active even if CommonDialog hook cannot bind across ALC
        }
    }

    private bool? HandleCommonDialog(object dialog)
    {
        if (_showFileDialogAsync is null) return false;

        var dt = dialog.GetType();
        var mode = dt.Name switch
        {
            "OpenFileDialog" => "open",
            "SaveFileDialog" => "save",
            "FolderBrowserDialog" => "folder",
            _ => null,
        };
        if (mode is null) return false;

        var title = dt.GetProperty("Title", BindingFlags.Public | BindingFlags.Instance)?.GetValue(dialog) as string
            ?? dt.GetProperty("Description", BindingFlags.Public | BindingFlags.Instance)?.GetValue(dialog) as string
            ?? string.Empty;
        var filter = dt.GetProperty("Filter", BindingFlags.Public | BindingFlags.Instance)?.GetValue(dialog) as string ?? string.Empty;
        var defaultExt = dt.GetProperty("DefaultExt", BindingFlags.Public | BindingFlags.Instance)?.GetValue(dialog) as string ?? string.Empty;
        var fileName = dt.GetProperty("FileName", BindingFlags.Public | BindingFlags.Instance)?.GetValue(dialog) as string
            ?? dt.GetProperty("SelectedPath", BindingFlags.Public | BindingFlags.Instance)?.GetValue(dialog) as string
            ?? string.Empty;
        var addExtension = mode != "folder" &&
            (dt.GetProperty("AddExtension", BindingFlags.Public | BindingFlags.Instance)?.GetValue(dialog) as bool? ?? true);

        var suggestedFileName = Path.GetFileName(fileName.Replace('\\', '/').TrimEnd('/'));
        var result = _showFileDialogAsync(new DcaFileDialogRequest(
            mode,
            title,
            filter,
            defaultExt,
            suggestedFileName,
            addExtension)).GetAwaiter().GetResult();

        if (!result.Accepted || string.IsNullOrWhiteSpace(result.FilePath))
        {
            return false;
        }

        if (mode == "folder")
        {
            dt.GetProperty("SelectedPath", BindingFlags.Public | BindingFlags.Instance)?.SetValue(dialog, result.FilePath);
            return true;
        }

        dt.GetProperty("FileName", BindingFlags.Public | BindingFlags.Instance)?.SetValue(dialog, result.FilePath);
        dt.GetProperty("FileNames", BindingFlags.Public | BindingFlags.Instance)?.SetValue(dialog, new[] { result.FilePath });

        if (mode == "save")
        {
            var downloadName = !string.IsNullOrWhiteSpace(result.FileName)
                ? result.FileName
                : Path.GetFileName(result.FilePath);
            _onFileSaveAccepted?.Invoke(result.FilePath, downloadName);
        }

        return true;
    }

    private void HookVisualStateChanges()
    {
        try
        {
            var pfAsm = ResolvePresentationFrameworkAssembly();
            var feType = pfAsm?.GetType("System.Windows.FrameworkElement");
            var evt = feType?.GetEvent("VisualStateChanged", BindingFlags.Public | BindingFlags.Static);
            if (feType is null || evt is null) return;

            Action<object, string> onChanged = (_, _) =>
            {
                if (!_initialized) return;
                lock (_visualSyncGate)
                {
                    if (_visualSyncPending) return;
                    _visualSyncPending = true;
                }
                _ = Task.Run(async () =>
                {
                    await Task.Delay(120);
                    lock (_visualSyncGate) { _visualSyncPending = false; }
                    try
                    {
                        SyncLiveWpfControlsToUi();
                        _onStateRefresh?.Invoke();
                        await _pushUiUpdate();
                    }
                    catch
                    {
                        // Ignore background push races during teardown
                    }
                });
            };

            var pEl = Expression.Parameter(feType, "el");
            var pProp = Expression.Parameter(typeof(string), "propName");
            var body = Expression.Invoke(
                Expression.Constant(onChanged),
                Expression.Convert(pEl, typeof(object)),
                pProp);
            var delType = typeof(Action<,>).MakeGenericType(feType, typeof(string));
            evt.AddEventHandler(null, Expression.Lambda(delType, body, pEl, pProp).Compile());
        }
        catch
        {
            // Keep session active even if visual change hook cannot bind across ALC
        }
    }

    private void HookWindowHandlers()
    {
        try
        {
            var pfAsm = ResolvePresentationFrameworkAssembly();
            var winType = pfAsm?.GetType("System.Windows.Window");
            if (winType is null) return;

            var showDialogProp = winType.GetProperty("ShowDialogHandler", BindingFlags.Public | BindingFlags.Static);
            var showProp = winType.GetProperty("ShowHandler", BindingFlags.Public | BindingFlags.Static);

            Func<object, bool?> showDialogFn = win => HandleModalWindow(win, blocking: true);
            Action<object> showFn = win => _ = HandleModalWindow(win, blocking: false);

            if (showDialogProp is not null)
            {
                var pWin = Expression.Parameter(winType, "win");
                var body = Expression.Invoke(Expression.Constant(showDialogFn), Expression.Convert(pWin, typeof(object)));
                var delType = typeof(Func<,>).MakeGenericType(winType, typeof(bool?));
                showDialogProp.SetValue(null, Expression.Lambda(delType, body, pWin).Compile());
            }

            if (showProp is not null)
            {
                var pWin = Expression.Parameter(winType, "win");
                var body = Expression.Invoke(Expression.Constant(showFn), Expression.Convert(pWin, typeof(object)));
                var delType = typeof(Action<>).MakeGenericType(winType);
                showProp.SetValue(null, Expression.Lambda(delType, body, pWin).Compile());
            }
        }
        catch
        {
            // Keep session active if Window hook cannot bind across ALC
        }
    }

    private bool? HandleModalWindow(object win, bool blocking)
    {
        var winType = win.GetType();
        var windowId = Guid.NewGuid().ToString("N");
        var closedSignal = blocking ? new ManualResetEventSlim(false) : null;
        var closedEvent = winType.GetEvent("Closed", BindingFlags.Public | BindingFlags.Instance);
        EventHandler closedHandler = (_, _) =>
        {
            closedSignal?.Set();
            if (!blocking)
            {
                _onModalWindowClose?.Invoke(windowId);
                _onStateRefresh?.Invoke();
                _ = _pushUiUpdate();
            }
        };
        closedEvent?.AddEventHandler(win, closedHandler);

        try
        {
            var dcProp = winType.GetProperty("DataContext", BindingFlags.Public | BindingFlags.Instance);
            var rootDc = _liveRootView.GetType().GetProperty("DataContext", BindingFlags.Public | BindingFlags.Instance)?.GetValue(_liveRootView);
            if (dcProp is { CanRead: true, CanWrite: true } && dcProp.GetValue(win) is null && rootDc is not null)
            {
                dcProp.SetValue(win, rootDc);
            }

            if (blocking)
            {
                try
                {
                    winType.GetMethod("RaiseLoaded", BindingFlags.Public | BindingFlags.Instance)?.Invoke(win, null);
                }
                catch (Exception ex)
                {
                    var rootEx = ex is TargetInvocationException tie && tie.InnerException is not null ? tie.InnerException : ex;
                    _log?.Invoke($"ModalWindow {winType.Name}.RaiseLoaded() threw {rootEx.GetType().Name}: {rootEx.Message}");
                }
            }

            var isClosed = winType.GetProperty("IsClosed", BindingFlags.Public | BindingFlags.Instance)?.GetValue(win) as bool? ?? false;
            if (isClosed)
            {
                return winType.GetProperty("DialogResult", BindingFlags.Public | BindingFlags.Instance)?.GetValue(win) as bool? ?? true;
            }

            var title = winType.GetProperty("Title", BindingFlags.Public | BindingFlags.Instance)?.GetValue(win) as string;
            if (string.IsNullOrWhiteSpace(title)) title = winType.Name;

            var hydrated = winType.GetProperty("HydratedBamlControl", BindingFlags.Public | BindingFlags.Instance)?.GetValue(win) as UiControl;
            if (hydrated is not null)
            {
                WireModalWindowButtons(win, hydrated);
                var winDc = (dcProp?.CanRead == true ? dcProp.GetValue(win) : null) ?? rootDc;
                if (winDc is not null)
                {
                    _ = LiveViewModelBridge.EvaluateBindings(hydrated, winDc);
                }
                SyncComponentControlsToUi(win, hydrated);
            }

            if (_onModalWindowOpen is not null)
            {
                _onModalWindowOpen(windowId, title, hydrated, () => CloseWindowSafe(win));
                if (blocking && closedSignal is not null)
                {
                    // Poll-wait with periodic state refresh so progress windows stay responsive until Close()
                    var deadline = Environment.TickCount64 + 120_000;
                    while (!closedSignal.Wait(250) && Environment.TickCount64 < deadline)
                    {
                        var closedNow = winType.GetProperty("IsClosed", BindingFlags.Public | BindingFlags.Instance)?.GetValue(win) as bool? ?? false;
                        if (closedNow) break;
                    }
                }
            }
            else if (blocking && closedSignal is not null)
            {
                // Headless mode (e.g., --exercise-ui): wait briefly for BackgroundWorker completion if active, then proceed
                closedSignal.Wait(3000);
                CloseWindowSafe(win);
            }

            return winType.GetProperty("DialogResult", BindingFlags.Public | BindingFlags.Instance)?.GetValue(win) as bool? ?? true;
        }
        finally
        {
            if (blocking)
            {
                _onModalWindowClose?.Invoke(windowId);
                closedEvent?.RemoveEventHandler(win, closedHandler);
                closedSignal?.Dispose();
                _onStateRefresh?.Invoke();
                SyncLiveWpfControlsToUi();
                _ = _pushUiUpdate();
            }
        }
    }

    private void WireModalWindowButtons(object win, UiControl hydrated)
    {
        var targets = ReadConnectedTargets(win);
        foreach (var btn in CollectAllControls(hydrated).OfType<UiButton>())
        {
            var connId = btn.ConnectionId;
            var ctrlName = btn.ControlName;
            btn.OnClick = () =>
            {
                object? target = null;
                if (!string.IsNullOrWhiteSpace(ctrlName))
                {
                    target = targets.FirstOrDefault(t => string.Equals(t.Name, ctrlName, StringComparison.OrdinalIgnoreCase)).Target;
                }
                if (target is null && connId is int cid)
                {
                    target = targets.FirstOrDefault(t => t.ConnId == cid).Target;
                }

                if (target is not null)
                {
                    var clickMethod = target.GetType().GetMethod("InvokeClick", AnyInstance)
                        ?? target.GetType().GetMethod("RaiseClick", AnyInstance);
                    clickMethod?.Invoke(target, null);

                    var isCancel = target.GetType().GetProperty("IsCancel", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target) as bool? ?? false;
                    var isDefault = target.GetType().GetProperty("IsDefault", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target) as bool? ?? false;
                    if (isCancel || isDefault)
                    {
                        if (isDefault)
                        {
                            var resProp = win.GetType().GetProperty("DialogResult", BindingFlags.Public | BindingFlags.Instance);
                            if (resProp is { CanWrite: true } && resProp.GetValue(win) is null)
                            {
                                resProp.SetValue(win, true);
                            }
                        }
                        CloseWindowSafe(win);
                    }
                }
                return Task.CompletedTask;
            };
        }
    }

    private static void CloseWindowSafe(object win)
    {
        try
        {
            win.GetType().GetMethod("Close", BindingFlags.Public | BindingFlags.Instance)?.Invoke(win, null);
        }
        catch
        {
            // Ignore close failures on already-disposed windows
        }
    }

    private void SyncLiveWpfControlsToUi()
    {
        SyncComponentControlsToUi(_liveRootView, _hydratedRoot);
        var active = _contentView is not null ? _contentProp?.GetValue(_contentView) : null;
        SyncComponentControlsToUi(active, _hydratedRoot);
    }

    private static void SyncComponentControlsToUi(object? component, UiControl uiRoot)
    {
        if (component is null) return;

        var byName = new Dictionary<string, UiControl>(StringComparer.OrdinalIgnoreCase);
        var byConnId = new Dictionary<int, UiControl>();
        foreach (var c in CollectAllControls(uiRoot))
        {
            if (!string.IsNullOrWhiteSpace(c.ControlName))
            {
                byName.TryAdd(c.ControlName, c);
            }
            if (c.ConnectionId is int cid && cid > 0)
            {
                byConnId.TryAdd(cid, c);
            }
        }

        foreach (var (connId, name, target) in ReadConnectedTargets(component))
        {
            UiControl? uiCtrl = null;
            if (!string.IsNullOrWhiteSpace(name))
            {
                byName.TryGetValue(name, out uiCtrl);
            }
            if (uiCtrl is null && connId > 0 && byConnId.TryGetValue(connId, out var connCandidate))
            {
                var nameCompatible = string.IsNullOrWhiteSpace(name) ||
                    string.IsNullOrWhiteSpace(connCandidate.ControlName) ||
                    string.Equals(connCandidate.ControlName, name, StringComparison.OrdinalIgnoreCase);
                var kindCompatible = connCandidate is not UiButton ||
                    target.GetType().Name is "Button" or "ToggleButton" or "RepeatButton" or "MenuItem" or "Hyperlink";
                if (nameCompatible && kindCompatible)
                {
                    uiCtrl = connCandidate;
                }
            }
            if (uiCtrl is null) continue;

            var tt = target.GetType();
            if (tt.GetProperty("IsEnabled", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target) is bool isEnabled)
            {
                uiCtrl.Enabled = isEnabled;
            }
            if (tt.GetProperty("IsVisible", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target) is bool isVisible)
            {
                uiCtrl.Visible = isVisible;
            }
            switch (uiCtrl)
            {
                case UiLabel lbl:
                {
                    var text = ExtractLiveControlLabel(target);
                    if (!string.IsNullOrEmpty(text) &&
                        !string.Equals(text, lbl.BindingPath, StringComparison.Ordinal))
                    {
                        lbl.Text = text;
                    }
                    break;
                }
                case UiButton btn:
                {
                    var text = ExtractLiveControlLabel(target);
                    if (!string.IsNullOrWhiteSpace(text))
                    {
                        btn.Text = text;
                    }
                    break;
                }
                case UiProgressBar pb:
                {
                    if (tt.GetProperty("Value", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target) is double val)
                    {
                        var max = tt.GetProperty("Maximum", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target) as double? ?? 100.0;
                        pb.Progress = (int)Math.Clamp(max > 0 ? (val * 100.0 / max) : val, 0, 100);
                    }
                    if (tt.GetProperty("IsIndeterminate", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target) is bool indet)
                    {
                        pb.Indeterminate = indet;
                    }
                    break;
                }
                case UiTextBox tb:
                {
                    var text = tt.GetProperty("Text", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target)?.ToString();
                    if (text is not null) tb.Value = text;
                    break;
                }
                case UiCheckBox chk:
                {
                    var text = ExtractLiveControlLabel(target);
                    if (!string.IsNullOrWhiteSpace(text))
                    {
                        chk.Text = text;
                    }
                    if (tt.GetProperty("IsChecked", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target) is bool b)
                    {
                        chk.Checked = b;
                    }
                    break;
                }
                case UiImage img:
                {
                    var srcObj = tt.GetProperty("Source", BindingFlags.Public | BindingFlags.Instance)?.GetValue(target);
                    var toDataUrl = srcObj?.GetType().GetMethod("ToDataUrl", BindingFlags.Public | BindingFlags.Instance, Type.EmptyTypes);
                    if (toDataUrl?.Invoke(srcObj, null) is string dataUrl && !string.IsNullOrWhiteSpace(dataUrl))
                    {
                        img.ImageSrc = dataUrl;
                    }
                    break;
                }
                case UiPanel panel when tt.Name is "TabItem" or "GroupBox" or "Expander":
                {
                    var text = ExtractLiveControlLabel(target);
                    if (!string.IsNullOrWhiteSpace(text))
                    {
                        panel.Text = text;
                    }
                    break;
                }
            }
        }
    }

    private static string? ExtractLiveControlLabel(object target)
    {
        var tt = target.GetType();
        foreach (var propName in new[] { "Text", "Header", "Content" })
        {
            var val = tt.GetProperty(propName, BindingFlags.Public | BindingFlags.Instance)?.GetValue(target);
            if (val is string s && !string.IsNullOrWhiteSpace(s))
            {
                return s.StartsWith('_') && s.Length > 1 ? s[1..] : s;
            }
            if (val is not null && val is not string)
            {
                var nested = val.GetType().GetProperty("Text", BindingFlags.Public | BindingFlags.Instance)?.GetValue(val) as string;
                if (!string.IsNullOrWhiteSpace(nested))
                {
                    return nested;
                }
            }
        }
        return null;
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
            if (target is not null)
            {
                list.Add((connId, name, target));
            }
        }

        return list;
    }

    private static Dictionary<string, object> ReadConnectedControls(object component)
    {
        var map = new Dictionary<string, object>(StringComparer.OrdinalIgnoreCase);
        foreach (var (_, name, target) in ReadConnectedTargets(component))
        {
            if (!string.IsNullOrWhiteSpace(name))
            {
                map[name] = target;
            }
        }
        return map;
    }

    private static IEnumerable<UiControl> CollectAllControls(UiControl root)
    {
        var stack = new Stack<UiControl>();
        stack.Push(root);
        while (stack.Count > 0)
        {
            var cur = stack.Pop();
            yield return cur;
            for (var i = cur.Children.Count - 1; i >= 0; i--)
            {
                stack.Push(cur.Children[i]);
            }
        }
    }
}
