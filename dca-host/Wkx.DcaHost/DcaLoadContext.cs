using System.IO.Compression;
using System.Reflection;
using System.Runtime.Loader;
using System.Xml.Linq;
using Wkx.EtsShim;
using Wkx.UiShim;

namespace Wkx.DcaHost;

public sealed record DcaInspectionReport(
    string AppId,
    string DisplayName,
    string AssemblyName,
    bool Is64BitCompatible,
    List<string> TargetApplications,
    List<string> ReferencedAssemblies,
    List<string> MissingDependencies,
    List<string> DiscoveredUiTypes,
    string? LoadError,
    UiControl? LoadedRootControl,
    List<string> HydratedBamlViews,
    object? LiveViewModel = null,
    List<string>? RuntimeActivationNotes = null,
    object? LiveRootView = null) : IDisposable
{
    public List<string> RuntimeActivationNotes { get; } = RuntimeActivationNotes ?? [];
    internal CollectibleDcaLoadContext? LoadContext { get; init; }
    internal string? TempDir { get; init; }
    internal string? PreviousWorkingDirectory { get; init; }
    internal DcaSynchronizationContext? SyncContext { get; init; }

    public void Dispose()
    {
        SyncContext?.Dispose();
        LoadContext?.Unload();
        if (!string.IsNullOrEmpty(PreviousWorkingDirectory) && Directory.Exists(PreviousWorkingDirectory))
        {
            try
            {
                Environment.CurrentDirectory = PreviousWorkingDirectory;
            }
            catch
            {
                // Ignore transient CWD restore error
            }
        }
        if (!string.IsNullOrEmpty(TempDir) && Directory.Exists(TempDir))
        {
            try
            {
                Directory.Delete(TempDir, recursive: true);
            }
            catch
            {
                // Ignore transient cleanup lock
            }
        }
    }
}

internal sealed class CollectibleDcaLoadContext : AssemblyLoadContext
{
    static CollectibleDcaLoadContext()
    {
        if (!UriParser.IsKnownScheme("pack"))
        {
            try
            {
                UriParser.Register(
                    new GenericUriParser(GenericUriParserOptions.GenericAuthority),
                    "pack",
                    -1);
            }
            catch (InvalidOperationException)
            {
                // Already registered
            }
        }
    }

    private readonly string _baseDir;
    private readonly string _shimsDir;

    public CollectibleDcaLoadContext(string baseDir, string? shimsDir = null)
        : base($"dca-{Guid.NewGuid():N}", isCollectible: true)
    {
        _baseDir = baseDir;
        _shimsDir = shimsDir ?? Path.Combine(AppContext.BaseDirectory, "shims");
    }

    protected override Assembly? Load(AssemblyName assemblyName)
    {
        if (assemblyName.Name is null) return null;

        // Share UI/ETS bridge contracts with Default ALC so instances work across ALC boundaries.
        if (string.Equals(assemblyName.Name, "Wkx.UiShim", StringComparison.OrdinalIgnoreCase) ||
            string.Equals(assemblyName.Name, "Wkx.EtsShim", StringComparison.OrdinalIgnoreCase))
        {
            return null;
        }

        // Prefer our clean-room host shims over framework stubs (e.g. WindowsBase).
        if (Directory.Exists(_shimsDir))
        {
            var shimPath = Path.Combine(_shimsDir, $"{assemblyName.Name}.dll");
            if (File.Exists(shimPath))
            {
                return LoadFromAssemblyPath(shimPath);
            }
        }

        // Let .NET Default ALC handle standard BCL / netstandard facades instead of stale
        // .NET Framework facade DLLs bundled inside .etsapp archives.
        if (IsBclOrFrameworkFacade(assemblyName.Name))
        {
            return null;
        }

        var candidate = Directory.EnumerateFiles(_baseDir, "*.dll")
            .FirstOrDefault(p => string.Equals(
                Path.GetFileNameWithoutExtension(p),
                assemblyName.Name,
                StringComparison.OrdinalIgnoreCase));
        return candidate is not null ? LoadFromAssemblyPath(candidate) : null;
    }

    private static bool IsBclOrFrameworkFacade(string name)
        => string.Equals(name, "mscorlib", StringComparison.OrdinalIgnoreCase) ||
           string.Equals(name, "netstandard", StringComparison.OrdinalIgnoreCase) ||
           string.Equals(name, "System", StringComparison.OrdinalIgnoreCase) ||
           string.Equals(name, "Microsoft.CSharp", StringComparison.OrdinalIgnoreCase) ||
           string.Equals(name, "Microsoft.Win32.Primitives", StringComparison.OrdinalIgnoreCase) ||
           name.StartsWith("System.", StringComparison.OrdinalIgnoreCase);
}

/// <summary>
/// Unpacks an <c>.etsapp</c> archive and safely inspects/loads its managed assembly inside a collectible
/// <see cref="AssemblyLoadContext"/>, capturing missing Windows/ETS host dependencies without crashing.
/// </summary>
public static class DcaPackageLoader
{
    private static int _defaultResolvingRegistered;

    private static void EnsureDefaultShimResolving()
    {
        if (Interlocked.Exchange(ref _defaultResolvingRegistered, 1) != 0) return;

        AssemblyLoadContext.Default.Resolving += (_, name) =>
        {
            if (string.Equals(name.Name, "System.Configuration.ConfigurationManager", StringComparison.OrdinalIgnoreCase))
            {
                var shimPath = Path.Combine(AppContext.BaseDirectory, "shims", "System.Configuration.ConfigurationManager.dll");
                if (File.Exists(shimPath))
                {
                    return AssemblyLoadContext.Default.LoadFromAssemblyPath(shimPath);
                }
            }
            return null;
        };
    }

    public static DcaInspectionReport LoadAndInspect(byte[] etsappZipBytes, DcaDeviceContext? deviceContext = null)
    {
        EnsureDefaultShimResolving();
        var tempDir = Path.Combine(Path.GetTempPath(), "wkx-dca-" + Guid.NewGuid().ToString("N"));
        var extractDir = Path.Combine(tempDir, "app");
        Directory.CreateDirectory(extractDir);

        using (var ms = new MemoryStream(etsappZipBytes, writable: false))
        using (var zip = new ZipArchive(ms, ZipArchiveMode.Read))
        {
            zip.ExtractToDirectory(extractDir, overwriteFiles: true);
        }

        var manifestFile = Directory.EnumerateFiles(extractDir, "*", SearchOption.AllDirectories)
            .FirstOrDefault(p => string.Equals(Path.GetFileName(p), "AddInManifest.xml", StringComparison.OrdinalIgnoreCase));
        if (manifestFile is null)
        {
            return new DcaInspectionReport(
                AppId: "unknown",
                DisplayName: "Invalid .etsapp",
                AssemblyName: "",
                Is64BitCompatible: true,
                TargetApplications: [],
                ReferencedAssemblies: [],
                MissingDependencies: [],
                DiscoveredUiTypes: [],
                LoadError: "Archive does not contain AddInManifest.xml",
                LoadedRootControl: null,
                HydratedBamlViews: []) { TempDir = tempDir };
        }

        var doc = XDocument.Load(manifestFile);
        var root = doc.Root;
        var appId = root?.Attribute("AppId")?.Value ?? "unknown";
        var asmFileName = root?.Attribute("AddInAssembly")?.Value ?? string.Empty;
        var displayName = root?.Descendants().FirstOrDefault(e =>
                e.Name.LocalName == "DisplayName" &&
                string.Equals(e.Attribute("LanguageId")?.Value, "en-US", StringComparison.OrdinalIgnoreCase))
            ?.Attribute("Name")?.Value
            ?? root?.Descendants().FirstOrDefault(e => e.Name.LocalName == "DisplayName")?.Attribute("Name")?.Value
            ?? appId;

        var is64 = !string.Equals(
            root?.Descendants().FirstOrDefault(e => e.Name.LocalName == "Configuration")
                ?.Attribute("Is64BitCompatible")?.Value,
            "false",
            StringComparison.OrdinalIgnoreCase);

        var targets = root?.Descendants()
            .Where(e => e.Name.LocalName == "ApplicationProgram")
            .Select(e => e.Attribute("Id")?.Value)
            .Where(id => !string.IsNullOrWhiteSpace(id))
            .Select(id => id!)
            .Distinct(StringComparer.OrdinalIgnoreCase)
            .ToList() ?? [];

        var asmPath = Directory.EnumerateFiles(extractDir, "*.dll", SearchOption.AllDirectories)
            .FirstOrDefault(p => string.Equals(Path.GetFileName(p), asmFileName, StringComparison.OrdinalIgnoreCase));
        if (asmPath is null)
        {
            return new DcaInspectionReport(
                appId, displayName, asmFileName, is64, targets, [], [], [],
                LoadError: $"AddInAssembly '{asmFileName}' not found inside archive",
                LoadedRootControl: null,
                HydratedBamlViews: []) { TempDir = tempDir };
        }

        var alc = new CollectibleDcaLoadContext(Path.GetDirectoryName(asmPath) ?? extractDir);
        var referenced = new List<string>();
        var missing = new List<string>();
        var discoveredUi = new List<string>();
        var hydratedBamlViews = new List<string>();
        var runtimeNotes = new List<string>();
        UiControl? rootControl = null;
        object? liveViewModel = null;
        object? liveRootView = null;
        string? loadError = null;

        var previousCwd = Environment.CurrentDirectory;
        var cwdSwitched = false;
        DcaSynchronizationContext? syncCtx = new DcaSynchronizationContext();
        syncCtx.OnUnhandledException += ex =>
        {
            lock (runtimeNotes)
            {
                if (runtimeNotes.Count < 80)
                {
                    runtimeNotes.Add($"Dispatcher exception ({ex.GetType().Name}): {ex.Message}");
                }
            }
        };
        try
        {
            if (OperatingSystem.IsWindows())
            {
                Environment.CurrentDirectory = extractDir;
            }
            else
            {
                var cwdDir = Path.Combine(tempDir, "cwd");
                Directory.CreateDirectory(cwdDir);
                CreateWindowsPathMirror(extractDir, cwdDir, appId);
                Environment.CurrentDirectory = cwdDir;
            }
            cwdSwitched = true;

            var asm = alc.LoadFromAssemblyPath(asmPath);
            var bundledDlls = Directory.EnumerateFiles(extractDir, "*.dll", SearchOption.AllDirectories)
                .Select(p => Path.GetFileNameWithoutExtension(p)!)
                .ToHashSet(StringComparer.OrdinalIgnoreCase);

            foreach (var r in asm.GetReferencedAssemblies())
            {
                var name = r.Name ?? r.FullName;
                referenced.Add($"{name} ({r.Version})");
                try
                {
                    alc.LoadFromAssemblyName(r);
                }
                catch (Exception ex) when (!bundledDlls.Contains(name))
                {
                    missing.Add($"{name} v{r.Version}: {ex.GetType().Name}");
                }
                catch
                {
                    missing.Add($"{name} v{r.Version}: bundled assembly failed to load");
                }
            }

            var candidateTypes = new List<Type>();
            try
            {
                foreach (var t in asm.GetTypes())
                {
                    if (t.IsAbstract || !t.IsPublic) continue;
                    candidateTypes.Add(t);
                    InspectLoadedType(t, deviceContext, discoveredUi, ref rootControl);
                }
            }
            catch (ReflectionTypeLoadException rtle)
            {
                foreach (var loaderEx in rtle.LoaderExceptions.OfType<Exception>())
                {
                    var msg = loaderEx.Message.Split('\n')[0].Trim();
                    if (!missing.Contains(msg)) missing.Add(msg);
                }
                foreach (var t in rtle.Types.OfType<Type>())
                {
                    if (t.IsAbstract || !t.IsPublic) continue;
                    candidateTypes.Add(t);
                    InspectLoadedType(t, deviceContext, discoveredUi, ref rootControl);
                }
            }

            var addInDir = Path.GetDirectoryName(asmPath) ?? extractDir;
            var previousSyncCtx = SynchronizationContext.Current;
            SynchronizationContext.SetSynchronizationContext(syncCtx);
            try
            {
                liveViewModel = TryActivateAddIn(alc, candidateTypes, deviceContext, addInDir, targets, runtimeNotes, out liveRootView);
            }
            finally
            {
                SynchronizationContext.SetSynchronizationContext(previousSyncCtx);
            }

            if (rootControl is null)
            {
                rootControl = TryHydrateBamlViews(alc, asm, hydratedBamlViews, missing);
            }
        }
        catch (Exception ex)
        {
            loadError = $"{ex.GetType().Name}: {ex.Message}";
            syncCtx?.Dispose();
            syncCtx = null;
            if (cwdSwitched && Directory.Exists(previousCwd))
            {
                try
                {
                    Environment.CurrentDirectory = previousCwd;
                    cwdSwitched = false;
                }
                catch
                {
                }
            }
        }

        List<string> snapshotNotes;
        lock (runtimeNotes)
        {
            snapshotNotes = runtimeNotes.ToList();
        }

        return new DcaInspectionReport(
            appId,
            displayName,
            asmFileName,
            is64,
            targets,
            referenced,
            missing.Distinct(StringComparer.OrdinalIgnoreCase).ToList(),
            discoveredUi.Distinct(StringComparer.Ordinal).Take(40).ToList(),
            loadError,
            rootControl,
            hydratedBamlViews,
            liveViewModel,
            snapshotNotes,
            liveRootView)
        {
            LoadContext = alc,
            TempDir = tempDir,
            PreviousWorkingDirectory = cwdSwitched ? previousCwd : null,
            SyncContext = syncCtx,
        };
    }

    private static void CreateWindowsPathMirror(string extractDir, string cwdDir, string appId)
    {
        var realDirs = Directory.EnumerateDirectories(extractDir, "*", SearchOption.AllDirectories)
            .OrderBy(d => d.Length)
            .ToList();
        var realFiles = Directory.EnumerateFiles(extractDir, "*", SearchOption.AllDirectories)
            .ToList();

        var prefixes = new[]
        {
            $"C:\\ProgramData\\KNX\\ETS5\\Apps\\AddIns\\{appId}",
            $"C:\\ProgramData\\KNX\\ETS6\\Apps\\AddIns\\{appId}",
        };

        static void TryCreateDirLink(string baseDir, string linkName, string targetDir)
        {
            if (string.IsNullOrEmpty(linkName) || linkName.Length > 250 || linkName.Contains('/')) return;
            var linkPath = Path.Combine(baseDir, linkName);
            if (File.Exists(linkPath) || Directory.Exists(linkPath)) return;
            try
            {
                Directory.CreateSymbolicLink(linkPath, targetDir);
            }
            catch
            {
            }
        }

        static void TryCreateFileLink(string baseDir, string linkName, string targetFile)
        {
            if (string.IsNullOrEmpty(linkName) || linkName.Length > 250 || linkName.Contains('/')) return;
            var linkPath = Path.Combine(baseDir, linkName);
            if (File.Exists(linkPath) || Directory.Exists(linkPath)) return;
            try
            {
                File.CreateSymbolicLink(linkPath, targetFile);
            }
            catch
            {
            }
        }

        foreach (var topDir in Directory.EnumerateDirectories(extractDir, "*", SearchOption.TopDirectoryOnly))
        {
            var name = Path.GetFileName(topDir);
            if (!string.IsNullOrEmpty(name)) TryCreateDirLink(cwdDir, name, topDir);
        }

        foreach (var topFile in Directory.EnumerateFiles(extractDir, "*", SearchOption.TopDirectoryOnly))
        {
            var name = Path.GetFileName(topFile);
            if (!string.IsNullOrEmpty(name)) TryCreateFileLink(cwdDir, name, topFile);
        }

        foreach (var prefix in prefixes)
        {
            TryCreateDirLink(cwdDir, prefix, extractDir);
            TryCreateDirLink(cwdDir, prefix + "\\", extractDir);
        }

        foreach (var dir in realDirs)
        {
            var relWin = Path.GetRelativePath(extractDir, dir).Replace('/', '\\');
            if (string.IsNullOrEmpty(relWin) || relWin == ".") continue;

            if (relWin.Contains('\\'))
            {
                TryCreateDirLink(cwdDir, relWin, dir);
            }
            TryCreateDirLink(cwdDir, relWin + "\\", dir);

            foreach (var prefix in prefixes)
            {
                TryCreateDirLink(cwdDir, $"{prefix}\\{relWin}", dir);
                TryCreateDirLink(cwdDir, $"{prefix}\\{relWin}\\", dir);
            }
        }

        foreach (var file in realFiles)
        {
            var relWin = Path.GetRelativePath(extractDir, file).Replace('/', '\\');
            if (string.IsNullOrEmpty(relWin) || relWin == ".") continue;

            if (relWin.Contains('\\'))
            {
                TryCreateFileLink(cwdDir, relWin, file);
            }

            foreach (var prefix in prefixes)
            {
                TryCreateFileLink(cwdDir, $"{prefix}\\{relWin}", file);
            }
        }
    }

    private static object? TryActivateAddIn(
        CollectibleDcaLoadContext alc,
        List<Type> candidateTypes,
        DcaDeviceContext? deviceContext,
        string addInDir,
        List<string> targetApplications,
        List<string> runtimeNotes,
        out object? liveRootView)
    {
        liveRootView = null;
        var entryType = candidateTypes.FirstOrDefault(t =>
            InheritsFromTypeName(t, "Knx.Ets.Sdk.AddIns.AddInViews.DcaAddInView") ||
            t.GetCustomAttributesData().Any(a => a.AttributeType.FullName == "System.AddIn.AddInAttribute"));

        if (entryType is null)
        {
            runtimeNotes.Add("No public DcaAddInView/[AddIn] entry type discovered.");
            return null;
        }

        runtimeNotes.Add($"Entry type discovered: {entryType.FullName}");

        object? instance;
        try
        {
            instance = Activator.CreateInstance(entryType);
            runtimeNotes.Add($"Instantiated {entryType.Name} successfully.");
        }
        catch (Exception ex)
        {
            var rootEx = ex is TargetInvocationException tie && tie.InnerException is not null ? tie.InnerException : ex;
            var msg = rootEx.Message.Split('\n')[0].Trim();
            runtimeNotes.Add($"Activation failed ({rootEx.GetType().Name}): {msg}");
            return null;
        }

        if (instance is null || deviceContext is null)
        {
            return null;
        }

        object? projectObj = null;
        object? deviceListObj = null;
        object? sp = null;
        Type? spType = null;
        Type? shimTraceType = null;
        Type? ctxType = null;
        Type? wpfAppType = null;
        object? initCtx = null;
        var firstChanceExceptions = new List<string>();
        EventHandler<System.Runtime.ExceptionServices.FirstChanceExceptionEventArgs>? fceHandler = (_, args) =>
        {
            if (firstChanceExceptions.Count >= 25) return;
            var e = args.Exception;
            var frame = e.StackTrace?.Split('\n', StringSplitOptions.RemoveEmptyEntries).FirstOrDefault()?.Trim();
            var msg = frame is null
                ? $"{e.GetType().FullName}: {e.Message.Split('\n')[0].Trim()}"
                : $"{e.GetType().FullName}: {e.Message.Split('\n')[0].Trim()} @ {frame}";
            if (!firstChanceExceptions.Contains(msg))
            {
                firstChanceExceptions.Add(msg);
            }
        };
        AppDomain.CurrentDomain.FirstChanceException += fceHandler;
        try
        {
            var interfaces = entryType.GetInterfaces().Select(i => i.FullName ?? i.Name).ToList();
            runtimeNotes.Add($"Entry interfaces: [{string.Join(", ", interfaces)}], baseType: {entryType.BaseType?.FullName ?? "none"}.");
            var sdkAsm = alc.LoadFromAssemblyName(new AssemblyName("Knx.Ets.Sdk"));
            var viewsAsm = alc.LoadFromAssemblyName(new AssemblyName("Knx.Ets.Sdk.AddIns.AddInViews"));
            var pfAsm = alc.LoadFromAssemblyName(new AssemblyName("PresentationFramework"));
            wpfAppType = pfAsm.GetType("System.Windows.Application");
            (wpfAppType?.GetProperty("ConnectionLog", BindingFlags.Public | BindingFlags.Static)?.GetValue(null) as System.Collections.IList)?.Clear();
            var msgBoxType = pfAsm.GetType("System.Windows.MessageBox");
            var msgBoxHandlerProp = msgBoxType?.GetProperty("Handler", BindingFlags.Public | BindingFlags.Static);
            if (msgBoxHandlerProp is not null && pfAsm.GetType("System.Windows.MessageBoxButton") is { } mbBtnType && pfAsm.GetType("System.Windows.MessageBoxImage") is { } mbImgType && pfAsm.GetType("System.Windows.MessageBoxResult") is { } mbResType)
            {
                var okVal = Enum.ToObject(mbResType, 1);
                var yesVal = Enum.ToObject(mbResType, 6);
                var p1 = System.Linq.Expressions.Expression.Parameter(typeof(string), "text");
                var p2 = System.Linq.Expressions.Expression.Parameter(typeof(string), "caption");
                var p3 = System.Linq.Expressions.Expression.Parameter(mbBtnType, "btn");
                var p4 = System.Linq.Expressions.Expression.Parameter(mbImgType, "img");
                Action<string, string> logAction = (t, c) => runtimeNotes.Add($"MessageBox('{c}'): {t}");
                var logCall = System.Linq.Expressions.Expression.Call(
                    System.Linq.Expressions.Expression.Constant(logAction),
                    typeof(Action<string, string>).GetMethod("Invoke")!,
                    p1,
                    p2);
                var retVal = System.Linq.Expressions.Expression.Constant(okVal, mbResType);
                var body = System.Linq.Expressions.Expression.Block(logCall, retVal);
                var delType = typeof(Func<,,,,>).MakeGenericType(typeof(string), typeof(string), mbBtnType, mbImgType, mbResType);
                var del = System.Linq.Expressions.Expression.Lambda(delType, body, p1, p2, p3, p4).Compile();
                msgBoxHandlerProp.SetValue(null, del);
            }
            shimTraceType = sdkAsm.GetType("Knx.Ets.Sdk.ShimTrace");
            shimTraceType?.GetMethod("Clear", BindingFlags.Public | BindingFlags.Static)?.Invoke(null, null);
            shimTraceType?.GetProperty("Enabled", BindingFlags.Public | BindingFlags.Static)?.SetValue(null, true);
            sdkAsm.GetType("Knx.Ets.Sdk.Network.DeviceManagement")
                ?.GetProperty("ActiveBus", BindingFlags.Public | BindingFlags.Static)
                ?.SetValue(null, deviceContext.Bus);

            spType = sdkAsm.GetType("Knx.Ets.Sdk.DcaServiceProvider");
            sp = spType is not null ? Activator.CreateInstance(spType, deviceContext) : null;

            var targetAppId = !string.IsNullOrWhiteSpace(deviceContext.ApplicationProgramId)
                ? deviceContext.ApplicationProgramId!
                : (targetApplications.FirstOrDefault() ?? deviceContext.AppId);
            var effectiveDeviceName = string.IsNullOrWhiteSpace(deviceContext.DeviceName)
                ? deviceContext.AppId
                : deviceContext.DeviceName;
            TryParseEtsAppId(targetAppId, out var mfrId, out var appNum, out var appVer);
            runtimeNotes.Add($"Target ApplicationProgramId='{targetAppId}' (mfr=0x{mfrId:X4}, appNum=0x{appNum:X4}, appVer=0x{appVer:X2}).");

            // Construct Project + Area + Line + Device DOM hierarchy in the add-in's ALC
            var projectType = sdkAsm.GetType("Knx.Ets.Sdk.Project.Project");
            var areaType = sdkAsm.GetType("Knx.Ets.Sdk.Project.Area");
            var lineType = sdkAsm.GetType("Knx.Ets.Sdk.Project.Line");
            var deviceType = sdkAsm.GetType("Knx.Ets.Sdk.Project.Device");
            var h2pType = sdkAsm.GetType("Knx.Ets.Sdk.Project.Hardware2Program");
            var prodType = sdkAsm.GetType("Knx.Ets.Sdk.Product.Product");
            var prodMfrType = sdkAsm.GetType("Knx.Ets.Sdk.Product.Manufacturer");
            var prodAppType = sdkAsm.GetType("Knx.Ets.Sdk.Product.ApplicationProgram");
            var prodH2pType = sdkAsm.GetType("Knx.Ets.Sdk.Product.Hardware2Program");
            var domObjType = sdkAsm.GetType("Knx.Ets.Sdk.DomObject");
            var commonAsm = alc.LoadFromAssemblyName(new AssemblyName("Knx.Ets.Common.Types"));
            var iaType = commonAsm.GetType("Knx.Ets.Common.Types.IndividualAddress");
            if (projectType is not null && deviceType is not null && domObjType is not null)
            {
                projectObj = Activator.CreateInstance(projectType);
                var areaObj = areaType is not null ? Activator.CreateInstance(areaType) : null;
                var lineObj = lineType is not null ? Activator.CreateInstance(lineType) : null;
                var devObj = Activator.CreateInstance(deviceType);
                if (projectObj is not null && devObj is not null)
                {
                    projectType.GetProperty("Id")?.SetValue(projectObj, "wkx-project");
                    projectType.GetProperty("Name")?.SetValue(projectObj, "wkx Project");
                    deviceType.GetProperty("Id")?.SetValue(devObj, deviceContext.DeviceId);
                    deviceType.GetProperty("Name")?.SetValue(devObj, effectiveDeviceName);
                    deviceType.GetProperty("Project")?.SetValue(devObj, projectObj);
                    deviceType.GetProperty("ApplicationProgramId")?.SetValue(devObj, targetAppId);
                    deviceType.GetProperty("Hardware2ProgramId")?.SetValue(devObj, targetAppId);

                    object? appProg = null;
                    var appProgType = sdkAsm.GetType("Knx.Ets.Sdk.Project.ApplicationProgram");
                    if (appProgType is not null)
                    {
                        appProg = Activator.CreateInstance(appProgType);
                        if (appProg is not null)
                        {
                            appProgType.GetProperty("Id")?.SetValue(appProg, targetAppId);
                            appProgType.GetProperty("ApplicationProgramId")?.SetValue(appProg, targetAppId);
                            appProgType.GetProperty("ApplicationNumber")?.SetValue(appProg, appNum);
                            appProgType.GetProperty("ApplicationVersion")?.SetValue(appProg, appVer);
                            appProgType.GetProperty("ManufacturerId")?.SetValue(appProg, mfrId);
                            appProgType.GetProperty("Manufacturer")?.SetValue(appProg, $"M-{mfrId:X4}");
                            deviceType.GetProperty("ApplicationProgram")?.SetValue(devObj, appProg);
                        }
                    }

                    if (h2pType is not null)
                    {
                        var h2p = Activator.CreateInstance(h2pType);
                        if (h2p is not null)
                        {
                            h2pType.GetProperty("Id")?.SetValue(h2p, targetAppId);
                            h2pType.GetProperty("ApplicationProgram")?.SetValue(h2p, appProg);
                            deviceType.GetProperty("Hardware2Program")?.SetValue(devObj, h2p);
                        }
                    }

                    if (prodType is not null)
                    {
                        var prod = Activator.CreateInstance(prodType);
                        if (prod is not null)
                        {
                            object? prodMfr = null;
                            if (prodMfrType is not null)
                            {
                                prodMfr = Activator.CreateInstance(prodMfrType);
                                if (prodMfr is not null)
                                {
                                    prodMfrType.GetProperty("Id")?.SetValue(prodMfr, $"M-{mfrId:X4}");
                                    prodMfrType.GetProperty("Name")?.SetValue(prodMfr, $"M-{mfrId:X4}");
                                    prodMfrType.GetProperty("RefId")?.SetValue(prodMfr, mfrId);
                                }
                            }

                            object? prodApp = null;
                            if (prodAppType is not null)
                            {
                                prodApp = Activator.CreateInstance(prodAppType);
                                if (prodApp is not null)
                                {
                                    prodAppType.GetProperty("Id")?.SetValue(prodApp, targetAppId);
                                    prodAppType.GetProperty("Name")?.SetValue(prodApp, deviceContext.AppId);
                                    prodAppType.GetProperty("ApplicationProgramId")?.SetValue(prodApp, targetAppId);
                                    prodAppType.GetProperty("ApplicationNumber")?.SetValue(prodApp, appNum);
                                    prodAppType.GetProperty("ApplicationVersion")?.SetValue(prodApp, appVer);
                                    prodAppType.GetProperty("ManufacturerId")?.SetValue(prodApp, mfrId);
                                    prodAppType.GetProperty("Manufacturer")?.SetValue(prodApp, prodMfr);
                                }
                            }

                            object? prodH2p = null;
                            if (prodH2pType is not null)
                            {
                                prodH2p = Activator.CreateInstance(prodH2pType);
                                if (prodH2p is not null)
                                {
                                    prodH2pType.GetProperty("Id")?.SetValue(prodH2p, targetAppId);
                                    prodH2pType.GetProperty("ApplicationProgram")?.SetValue(prodH2p, prodApp);
                                }
                            }

                            prodType.GetProperty("Id")?.SetValue(prod, targetAppId);
                            prodType.GetProperty("Name")?.SetValue(prod, deviceContext.AppId);
                            prodType.GetProperty("Text")?.SetValue(prod, deviceContext.AppId);
                            prodType.GetProperty("VisibleDescription")?.SetValue(prod, deviceContext.AppId);
                            prodType.GetProperty("OrderNumber")?.SetValue(prod, targetAppId);
                            prodType.GetProperty("Manufacturer")?.SetValue(prod, prodMfr);
                            prodType.GetProperty("Hardware2Program")?.SetValue(prod, prodH2p);
                            prodType.GetProperty("ApplicationProgram")?.SetValue(prod, prodApp);
                            deviceType.GetProperty("Product")?.SetValue(devObj, prod);
                        }
                    }

                    if (iaType is not null)
                    {
                        var parseMethod = iaType.GetMethod("Parse", BindingFlags.Public | BindingFlags.Static, [typeof(string)]);
                        if (parseMethod is not null)
                        {
                            var paText = string.IsNullOrWhiteSpace(deviceContext.IndividualAddress)
                                ? "1.1.77"
                                : deviceContext.IndividualAddress;
                            var pa = parseMethod.Invoke(null, [paText]);
                            var iaProp = deviceType.GetProperty("IndividualAddress");
                            if (iaProp is not null && pa is not null)
                            {
                                if (iaProp.PropertyType == typeof(ushort?) || iaProp.PropertyType == typeof(ushort))
                                {
                                    var rawVal = iaType.GetProperty("RawAddress")?.GetValue(pa);
                                    if (rawVal is ushort rawAddr)
                                    {
                                        iaProp.SetValue(devObj, iaProp.PropertyType == typeof(ushort?) ? (ushort?)rawAddr : rawAddr);
                                    }
                                }
                                else
                                {
                                    iaProp.SetValue(devObj, pa);
                                }
                            }
                        }
                    }

                    // Populate ParameterInstanceRefs from loaded device parameters (or baseline "0" entry)
                    var pirType = sdkAsm.GetType("Knx.Ets.Sdk.Project.ParameterInstanceRef");
                    var pParamType = sdkAsm.GetType("Knx.Ets.Sdk.Product.MemoryParameter")
                        ?? sdkAsm.GetType("Knx.Ets.Sdk.Product.Parameter");
                    var pParamRefType = sdkAsm.GetType("Knx.Ets.Sdk.Product.ParameterRef");
                    var pParamTypeType = sdkAsm.GetType("Knx.Ets.Sdk.Product.ParameterType");
                    var pEnumType = sdkAsm.GetType("Knx.Ets.Sdk.Product.Enumeration");
                    var pMemoryType = sdkAsm.GetType("Knx.Ets.Sdk.Product.Memory");
                    var sharedMemory = pMemoryType is not null ? Activator.CreateInstance(pMemoryType) : null;
                    Action<string, string> persistParameter = (refId, newVal) =>
                    {
                        if (!string.IsNullOrEmpty(refId))
                        {
                            _ = Task.Run(() => deviceContext.WriteParameterAsync(refId, newVal));
                        }
                    };
                    if (pirType is not null && deviceType.GetProperty("ParameterInstanceRefs")?.GetValue(devObj) is System.Collections.IList pirList)
                    {
                        var paramEntries = deviceContext.InitialParameters.Count > 0
                            ? deviceContext.InitialParameters.Select(kv => (Id: kv.Key, Name: kv.Key, Value: kv.Value))
                            : [("0", "Default", "0")];
                        foreach (var (paramId, paramName, paramValue) in paramEntries)
                        {
                            deviceContext.InitialParameterMetadata.TryGetValue(paramId, out var meta);
                            var pir = Activator.CreateInstance(pirType);
                            if (pir is null) continue;
                            pirType.GetProperty("Id")?.SetValue(pir, paramId);
                            pirType.GetProperty("Name")?.SetValue(pir, paramName);
                            pirType.GetProperty("RefId")?.SetValue(pir, paramId);
                            pirType.GetProperty("Value")?.SetValue(pir, paramValue);
                            pirType.GetProperty("ValueChangedCallback")?.SetValue(pir, persistParameter);

                            object? prodParamTypeObj = null;
                            if (pParamTypeType is not null && meta is not null)
                            {
                                prodParamTypeObj = Activator.CreateInstance(pParamTypeType);
                                if (prodParamTypeObj is not null)
                                {
                                    pParamTypeType.GetProperty("Id")?.SetValue(prodParamTypeObj, $"{paramId}_PT");
                                    pParamTypeType.GetProperty("Name")?.SetValue(prodParamTypeObj, meta.Text);
                                    pParamTypeType.GetProperty("MinInclusive")?.SetValue(prodParamTypeObj, meta.MinInclusive);
                                    pParamTypeType.GetProperty("MaxInclusive")?.SetValue(prodParamTypeObj, meta.MaxInclusive);
                                    if (pEnumType is not null &&
                                        meta.Options.Count > 0 &&
                                        pParamTypeType.GetProperty("Enumerations")?.GetValue(prodParamTypeObj) is System.Collections.IList enumList)
                                    {
                                        var order = 0;
                                        foreach (var (optVal, optText) in meta.Options)
                                        {
                                            var enumObj = Activator.CreateInstance(pEnumType);
                                            if (enumObj is null) continue;
                                            pEnumType.GetProperty("Id")?.SetValue(enumObj, $"{paramId}_E{order}");
                                            pEnumType.GetProperty("Value")?.SetValue(enumObj, optVal);
                                            pEnumType.GetProperty("Text")?.SetValue(enumObj, optText);
                                            pEnumType.GetProperty("DisplayOrder")?.SetValue(enumObj, order++);
                                            enumList.Add(enumObj);
                                        }
                                    }
                                }
                            }

                            object? prodParam = null;
                            if (pParamType is not null)
                            {
                                prodParam = Activator.CreateInstance(pParamType);
                                if (prodParam is not null)
                                {
                                    pParamType.GetProperty("Id")?.SetValue(prodParam, paramId);
                                    pParamType.GetProperty("Name")?.SetValue(prodParam, paramName);
                                    pParamType.GetProperty("Text")?.SetValue(prodParam, meta?.Text ?? paramName);
                                    pParamType.GetProperty("Value")?.SetValue(prodParam, paramValue);
                                    pParamType.GetProperty("DefaultValue")?.SetValue(prodParam, meta?.DefaultValue ?? paramValue);
                                    if (meta is not null)
                                    {
                                        pParamType.GetProperty("Access")?.SetValue(prodParam, meta.Access);
                                        if (meta.Offset is { } off)
                                        {
                                            pParamType.GetProperty("Offset")?.SetValue(prodParam, off);
                                            pParamType.GetProperty("MemoryOffset")?.SetValue(prodParam, off);
                                        }
                                        if (meta.BitOffset is { } bo)
                                        {
                                            pParamType.GetProperty("BitOffset")?.SetValue(prodParam, bo);
                                        }
                                    }
                                    if (prodParamTypeObj is not null)
                                    {
                                        pParamType.GetProperty("ParameterType")?.SetValue(prodParam, prodParamTypeObj);
                                    }
                                    if (sharedMemory is not null)
                                    {
                                        pParamType.GetProperty("Memory")?.SetValue(prodParam, sharedMemory);
                                    }
                                }
                            }
                            if (pParamRefType is not null)
                            {
                                var pr = Activator.CreateInstance(pParamRefType);
                                if (pr is not null)
                                {
                                    pParamRefType.GetProperty("Id")?.SetValue(pr, paramId);
                                    pParamRefType.GetProperty("Name")?.SetValue(pr, paramName);
                                    pParamRefType.GetProperty("RefId")?.SetValue(pr, paramId);
                                    pParamRefType.GetProperty("Text")?.SetValue(pr, meta?.Text ?? paramName);
                                    pParamRefType.GetProperty("Value")?.SetValue(pr, paramValue);
                                    pParamRefType.GetProperty("DefaultValue")?.SetValue(pr, meta?.DefaultValue ?? paramValue);
                                    if (meta is not null)
                                    {
                                        pParamRefType.GetProperty("Access")?.SetValue(pr, meta.Access);
                                    }
                                    if (prodParam is not null)
                                    {
                                        pParamRefType.GetProperty("Parameter")?.SetValue(pr, prodParam);
                                    }
                                    pirType.GetProperty("ParameterRef")?.SetValue(pir, pr);
                                }
                            }
                            pirList.Add(pir);
                        }
                    }

                    // Populate Project.GroupAddresses from project graph
                    var gaType = sdkAsm.GetType("Knx.Ets.Sdk.Project.GroupAddress");
                    var gaCommonType = commonAsm.GetType("Knx.Ets.Common.Types.GroupAddress");
                    var gaTryParse = gaCommonType?.GetMethod("TryParse", BindingFlags.Public | BindingFlags.Static, [typeof(string), gaCommonType.MakeByRefType()]);
                    var projGaList = projectType.GetProperty("GroupAddresses")?.GetValue(projectObj) as System.Collections.IList;
                    var gaById = new Dictionary<string, object>(StringComparer.OrdinalIgnoreCase);
                    var gaByAddress = new Dictionary<string, object>(StringComparer.OrdinalIgnoreCase);
                    if (gaType is not null && projGaList is not null)
                    {
                        foreach (var gaMeta in deviceContext.InitialGroupAddresses)
                        {
                            var gaObj = Activator.CreateInstance(gaType);
                            if (gaObj is null) continue;
                            gaType.GetProperty("Id")?.SetValue(gaObj, gaMeta.Id);
                            gaType.GetProperty("Name")?.SetValue(gaObj, gaMeta.Name);
                            gaType.GetProperty("DatapointType")?.SetValue(gaObj, gaMeta.DatapointType);
                            gaType.GetProperty("Description")?.SetValue(gaObj, gaMeta.Description);
                            if (gaTryParse is not null)
                            {
                                var args = new object?[] { gaMeta.Address, null };
                                if ((bool?)gaTryParse.Invoke(null, args) == true && args[1] is not null)
                                {
                                    gaType.GetProperty("Address")?.SetValue(gaObj, args[1]);
                                }
                            }
                            projGaList.Add(gaObj);
                            if (!string.IsNullOrWhiteSpace(gaMeta.Id)) gaById[gaMeta.Id] = gaObj;
                            if (!string.IsNullOrWhiteSpace(gaMeta.Address)) gaByAddress[gaMeta.Address] = gaObj;
                        }
                    }

                    // Populate Device.ComObjects & Device.ComObjectInstanceRefs from active_com_objects + initial links
                    if (deviceContext.InitialComObjects.Count > 0)
                    {
                        var projCoType = sdkAsm.GetType("Knx.Ets.Sdk.Project.ComObject");
                        var projCoList = deviceType.GetProperty("ComObjects")?.GetValue(devObj) as System.Collections.IList;
                        var coirType = sdkAsm.GetType("Knx.Ets.Sdk.Project.ComObjectInstanceRef");
                        var coirList = deviceType.GetProperty("ComObjectInstanceRefs")?.GetValue(devObj) as System.Collections.IList;
                        var prodCoType = sdkAsm.GetType("Knx.Ets.Sdk.Product.ComObject");
                        var prodCoRefType = sdkAsm.GetType("Knx.Ets.Sdk.Product.ComObjectRef");
                        Action<string, string> persistLinkAdd = (coRefId, gaId) =>
                        {
                            if (!string.IsNullOrEmpty(coRefId) && !string.IsNullOrEmpty(gaId))
                            {
                                _ = Task.Run(() => deviceContext.LinkComObjectAsync(coRefId, gaId));
                            }
                        };
                        Action<string, string> persistLinkRemove = (coRefId, gaId) =>
                        {
                            if (!string.IsNullOrEmpty(coRefId) && !string.IsNullOrEmpty(gaId))
                            {
                                _ = Task.Run(() => deviceContext.UnlinkComObjectAsync(coRefId, gaId));
                            }
                        };
                        var linksByCoRef = deviceContext.InitialLinks
                            .GroupBy(l => l.ComObjectRefId, StringComparer.OrdinalIgnoreCase)
                            .ToDictionary(g => g.Key, g => g.ToList(), StringComparer.OrdinalIgnoreCase);

                        foreach (var coMeta in deviceContext.InitialComObjects)
                        {
                            linksByCoRef.TryGetValue(coMeta.ComObjectRefId, out var coLinks);

                            if (projCoType is not null && projCoList is not null)
                            {
                                var projCo = Activator.CreateInstance(projCoType);
                                if (projCo is not null)
                                {
                                    projCoType.GetProperty("Id")?.SetValue(projCo, coMeta.ComObjectRefId);
                                    projCoType.GetProperty("Name")?.SetValue(projCo, coMeta.Name);
                                    projCoType.GetProperty("Number")?.SetValue(projCo, coMeta.Number);
                                    projCoType.GetProperty("Text")?.SetValue(projCo, coMeta.Text);
                                    if (coLinks is not null &&
                                        projCoType.GetProperty("GroupAddresses")?.GetValue(projCo) is System.Collections.IList coGaList)
                                    {
                                        foreach (var lk in coLinks)
                                        {
                                            if (gaById.TryGetValue(lk.GroupAddressId, out var gaObj) ||
                                                gaByAddress.TryGetValue(lk.GroupAddress, out gaObj))
                                            {
                                                coGaList.Add(gaObj);
                                            }
                                        }
                                    }
                                    projCoList.Add(projCo);
                                }
                            }

                            if (coirType is not null && coirList is not null)
                            {
                                var coir = Activator.CreateInstance(coirType);
                                if (coir is null) continue;
                                coirType.GetProperty("Id")?.SetValue(coir, coMeta.ComObjectRefId);
                                coirType.GetProperty("Name")?.SetValue(coir, coMeta.Name);
                                coirType.GetProperty("RefId")?.SetValue(coir, coMeta.ComObjectRefId);
                                coirType.GetProperty("Number")?.SetValue(coir, coMeta.Number);
                                coirType.GetProperty("Text")?.SetValue(coir, coMeta.Text);
                                coirType.GetProperty("FunctionText")?.SetValue(coir, coMeta.FunctionText);
                                coirType.GetProperty("ObjectSize")?.SetValue(coir, coMeta.ObjectSize);
                                coirType.GetProperty("DatapointType")?.SetValue(coir, coMeta.DatapointType);

                                if (prodCoRefType is not null)
                                {
                                    var prodCoRef = Activator.CreateInstance(prodCoRefType);
                                    if (prodCoRef is not null)
                                    {
                                        prodCoRefType.GetProperty("Id")?.SetValue(prodCoRef, coMeta.ComObjectRefId);
                                        prodCoRefType.GetProperty("Name")?.SetValue(prodCoRef, coMeta.Name);
                                        prodCoRefType.GetProperty("RefId")?.SetValue(prodCoRef, coMeta.ComObjectRefId);
                                        prodCoRefType.GetProperty("Number")?.SetValue(prodCoRef, coMeta.Number);
                                        prodCoRefType.GetProperty("Text")?.SetValue(prodCoRef, coMeta.Text);
                                        prodCoRefType.GetProperty("FunctionText")?.SetValue(prodCoRef, coMeta.FunctionText);
                                        prodCoRefType.GetProperty("ObjectSize")?.SetValue(prodCoRef, coMeta.ObjectSize);
                                        prodCoRefType.GetProperty("DatapointType")?.SetValue(prodCoRef, coMeta.DatapointType);
                                        if (prodCoType is not null)
                                        {
                                            var prodCo = Activator.CreateInstance(prodCoType);
                                            if (prodCo is not null)
                                            {
                                                prodCoType.GetProperty("Id")?.SetValue(prodCo, coMeta.ComObjectRefId);
                                                prodCoType.GetProperty("Name")?.SetValue(prodCo, coMeta.Name);
                                                prodCoType.GetProperty("Number")?.SetValue(prodCo, coMeta.Number);
                                                prodCoType.GetProperty("Text")?.SetValue(prodCo, coMeta.Text);
                                                prodCoType.GetProperty("FunctionText")?.SetValue(prodCo, coMeta.FunctionText);
                                                prodCoType.GetProperty("ObjectSize")?.SetValue(prodCo, coMeta.ObjectSize);
                                                prodCoType.GetProperty("DatapointType")?.SetValue(prodCo, coMeta.DatapointType);
                                                prodCoRefType.GetProperty("ComObject")?.SetValue(prodCoRef, prodCo);
                                            }
                                        }
                                        coirType.GetProperty("ComObjectRef")?.SetValue(coir, prodCoRef);
                                    }
                                }

                                if (coLinks is not null)
                                {
                                    var linkMethod = coirType.GetMethod("Link");
                                    foreach (var lk in coLinks)
                                    {
                                        if (gaById.TryGetValue(lk.GroupAddressId, out var gaObj) ||
                                            gaByAddress.TryGetValue(lk.GroupAddress, out gaObj))
                                        {
                                            linkMethod?.Invoke(coir, [gaObj]);
                                        }
                                    }
                                }

                                coirType.GetProperty("LinkAddedCallback")?.SetValue(coir, persistLinkAdd);
                                coirType.GetProperty("LinkRemovedCallback")?.SetValue(coir, persistLinkRemove);
                                coirList.Add(coir);
                            }
                        }
                    }

                    // Populate DeviceBinaryData entries and wire write-back persistence to wkx.db
                    var binDatasObj = deviceType.GetProperty("BinaryDatas")?.GetValue(devObj);
                    var binDataType = sdkAsm.GetType("Knx.Ets.Sdk.Project.DeviceBinaryData");
                    var binDataDict = deviceType.GetProperty("BinaryData")?.GetValue(devObj) as IDictionary<string, byte[]>;
                    Action<string, byte[]> persistBinary = (name, bytes) => _ = deviceContext.WriteBinaryDataAsync(name, bytes);
                    if (binDatasObj is System.Collections.IList binDatasList && binDataType is not null)
                    {
                        foreach (var (blobName, blobBytes) in deviceContext.InitialBinaryData)
                        {
                            var entry = Activator.CreateInstance(binDataType);
                            if (entry is null) continue;
                            binDataType.GetProperty("Id")?.SetValue(entry, blobName);
                            binDataType.GetProperty("Name")?.SetValue(entry, blobName);
                            binDataType.GetProperty("Data")?.SetValue(entry, blobBytes);
                            binDataType.GetProperty("OnDataChanged")?.SetValue(entry, persistBinary);
                            binDatasList.Add(entry);
                            if (binDataDict is not null)
                            {
                                binDataDict[blobName] = blobBytes;
                            }
                        }
                        binDatasObj.GetType().GetProperty("OnDataChanged")?.SetValue(binDatasObj, persistBinary);
                    }

                    if (areaObj is not null && lineObj is not null)
                    {
                        areaType?.GetProperty("Id")?.SetValue(areaObj, "area-1");
                        areaType?.GetProperty("Name")?.SetValue(areaObj, "Area 1");
                        areaType?.GetProperty("Parent")?.SetValue(areaObj, projectObj);
                        lineType?.GetProperty("Id")?.SetValue(lineObj, "line-1");
                        lineType?.GetProperty("Name")?.SetValue(lineObj, "Line 1");
                        lineType?.GetProperty("Parent")?.SetValue(lineObj, areaObj);
                        deviceType.GetProperty("Parent")?.SetValue(devObj, lineObj);
                        (lineType?.GetProperty("Devices")?.GetValue(lineObj) as System.Collections.IList)?.Add(devObj);
                        (areaType?.GetProperty("Lines")?.GetValue(areaObj) as System.Collections.IList)?.Add(lineObj);
                        (projectType.GetProperty("Areas")?.GetValue(projectObj) as System.Collections.IList)?.Add(areaObj);
                    }

                    var devicesList = projectType.GetProperty("Devices")?.GetValue(projectObj) as System.Collections.IList;
                    devicesList?.Add(devObj);

                    var listGeneric = typeof(List<>).MakeGenericType(deviceType);
                    var devList = Activator.CreateInstance(listGeneric) as System.Collections.IList;
                    devList?.Add(devObj);
                    deviceListObj = devList;
                }
            }

            ctxType = viewsAsm.GetType("Knx.Ets.Sdk.AddIns.AddInViews.WkxInitializationContext");
            initCtx = ctxType is not null && sp is not null
                ? Activator.CreateInstance(ctxType, sp, addInDir)
                : null;
            var appType = sdkAsm.GetType("Knx.Ets.Sdk.EtsApplication");
            if (initCtx is not null && appType is not null && sp is not null)
            {
                var appObj = Activator.CreateInstance(appType, sp);
                if (appObj is not null && projectObj is not null)
                {
                    (appType.GetProperty("Projects")?.GetValue(appObj) as System.Collections.IList)?.Add(projectObj);
                }
                ctxType?.GetProperty("Application")?.SetValue(initCtx, appObj);
                ctxType?.GetProperty("Project")?.SetValue(initCtx, projectObj);
            }

            // Clear host setup accesses so ShimTrace only records reads done by the add-in itself.
            shimTraceType?.GetMethod("Clear", BindingFlags.Public | BindingFlags.Static)?.Invoke(null, null);

            var initMethods = entryType
                .GetMethods(BindingFlags.Public | BindingFlags.Instance)
                .Where(m => m.Name == "Initialize" && m.GetParameters().Length == 1)
                .ToList();

            var ctxInit = initCtx is not null
                ? initMethods.FirstOrDefault(m => m.GetParameters()[0].ParameterType.IsInstanceOfType(initCtx))
                : null;
            var spInit = sp is not null
                ? initMethods.FirstOrDefault(m => m.GetParameters()[0].ParameterType.IsInstanceOfType(sp))
                : null;

            if (ctxInit is not null && initCtx is not null)
            {
                ctxInit.Invoke(instance, [initCtx]);
                runtimeNotes.Add($"Invoked Initialize({ctxInit.GetParameters()[0].ParameterType.Name}) cleanly.");
            }
            else if (spInit is not null && sp is not null)
            {
                spInit.Invoke(instance, [sp]);
                runtimeNotes.Add($"Invoked Initialize({spInit.GetParameters()[0].ParameterType.Name}) cleanly.");
            }
            else
            {
                runtimeNotes.Add("No compatible 1-argument Initialize(...) overload matched.");
            }

            if (projectObj is not null)
            {
                var onProjectOpened = entryType.GetMethod("OnProjectOpened", BindingFlags.Public | BindingFlags.Instance);
                if (onProjectOpened is not null &&
                    onProjectOpened.GetParameters().Length == 1 &&
                    onProjectOpened.GetParameters()[0].ParameterType.IsInstanceOfType(projectObj))
                {
                    onProjectOpened.Invoke(instance, [projectObj]);
                    runtimeNotes.Add("Invoked OnProjectOpened(Project) cleanly.");
                }
            }
        }
        catch (Exception ex)
        {
            var rootEx = ex is TargetInvocationException tie && tie.InnerException is not null ? tie.InnerException : ex;
            runtimeNotes.Add($"Initialize/OpenProject failed ({rootEx.GetType().Name}): {rootEx.Message.Split('\n')[0].Trim()}");
            return null;
        }

        try
        {
            object? viewObj = null;

            var selChanged = entryType.GetMethod("Ets4SelectionChanged", BindingFlags.Public | BindingFlags.Instance);
            if (selChanged is not null &&
                selChanged.GetParameters().Length == 1 &&
                deviceListObj is not null &&
                selChanged.GetParameters()[0].ParameterType.IsInstanceOfType(deviceListObj))
            {
                selChanged.Invoke(instance, [deviceListObj]);
                runtimeNotes.Add("Invoked Ets4SelectionChanged cleanly.");
            }

            var getDcaUi = entryType.GetMethod("GetDcaUi", BindingFlags.Public | BindingFlags.Instance);
            if (getDcaUi is not null && getDcaUi.GetParameters().Length == 1)
            {
                var paramType = getDcaUi.GetParameters()[0].ParameterType;
                runtimeNotes.Add($"GetDcaUi signature: ({paramType.FullName}) -> {getDcaUi.ReturnType.FullName}.");
                if (deviceListObj is not null && paramType.IsInstanceOfType(deviceListObj))
                {
                    viewObj = getDcaUi.Invoke(instance, [deviceListObj]);
                    runtimeNotes.Add($"Invoked GetDcaUi({paramType.Name}) => {(viewObj?.GetType().FullName ?? "null")}.");
                }
                else
                {
                    runtimeNotes.Add($"GetDcaUi parameter type mismatch: expected {paramType.FullName}.");
                }
            }

            if (viewObj is null)
            {
                var getSidebar = entryType.GetMethod("GetSidebarControl", BindingFlags.Public | BindingFlags.Instance);
                if (getSidebar is not null &&
                    getSidebar.GetParameters().Length == 1 &&
                    deviceListObj is not null &&
                    getSidebar.GetParameters()[0].ParameterType.IsInstanceOfType(deviceListObj))
                {
                    viewObj = getSidebar.Invoke(instance, [deviceListObj]);
                    runtimeNotes.Add($"Invoked GetSidebarControl(IEnumerable<DomObject>) => {(viewObj?.GetType().FullName ?? "null")}.");
                }
            }

            if (viewObj is null)
            {
                var getAddInUi = entryType.GetMethod("GetAddInUI", BindingFlags.Public | BindingFlags.Instance, Type.EmptyTypes);
                if (getAddInUi is not null)
                {
                    viewObj = getAddInUi.Invoke(instance, null);
                    runtimeNotes.Add($"Invoked GetAddInUI() => {(viewObj?.GetType().FullName ?? "null")}.");
                }
            }

            if (viewObj is null)
            {
                var createViewMethod = entryType.GetMethod("CreateView", BindingFlags.Public | BindingFlags.Instance, Type.EmptyTypes)
                    ?? entryType.GetMethod("GetView", BindingFlags.Public | BindingFlags.Instance, Type.EmptyTypes)
                    ?? entryType.GetMethod("GetContent", BindingFlags.Public | BindingFlags.Instance, Type.EmptyTypes)
                    ?? entryType.GetMethod("CreateControl", BindingFlags.Public | BindingFlags.Instance, Type.EmptyTypes);
                viewObj = createViewMethod?.Invoke(instance, null);
                if (viewObj is null && createViewMethod?.Name == "CreateView")
                {
                    viewObj = entryType.GetMethod("GetView", BindingFlags.Public | BindingFlags.Instance, Type.EmptyTypes)
                        ?.Invoke(instance, null);
                }
            }

            if (viewObj is null)
            {
                var viewProp = entryType.GetProperty("Content", BindingFlags.Public | BindingFlags.Instance)
                    ?? entryType.GetProperty("View", BindingFlags.Public | BindingFlags.Instance);
                viewObj = viewProp?.GetValue(instance);
            }

            if (viewObj is null)
            {
                if (sp is not null && spType?.GetProperty("RequestedServiceTypes")?.GetValue(sp) is IEnumerable<string> svcReq)
                {
                    var reqList = svcReq.ToList();
                    if (reqList.Count > 0)
                    {
                        runtimeNotes.Add($"Requested services: [{string.Join(", ", reqList)}].");
                    }
                }
                var declaredMethods = entryType
                    .GetMethods(BindingFlags.Public | BindingFlags.Instance | BindingFlags.DeclaredOnly)
                    .Select(m => $"{m.Name}({string.Join(", ", m.GetParameters().Select(p => p.ParameterType.Name))})");
                var declaredProps = entryType
                    .GetProperties(BindingFlags.Public | BindingFlags.Instance | BindingFlags.DeclaredOnly)
                    .Select(p => $"{p.PropertyType.Name} {p.Name}");
                runtimeNotes.Add($"Declared members on {entryType.Name}: methods=[{string.Join("; ", declaredMethods)}], props=[{string.Join("; ", declaredProps)}].");
                return null;
            }

            liveRootView = viewObj;
            runtimeNotes.Add($"Activated view: {viewObj.GetType().FullName}.");
            var dcProp = viewObj.GetType().GetProperty("DataContext", BindingFlags.Public | BindingFlags.Instance);
            var dc = dcProp?.GetValue(viewObj);
            if (dc is not null)
            {
                runtimeNotes.Add($"Captured DataContext ViewModel: {dc.GetType().FullName}.");
                return dc;
            }

            runtimeNotes.Add($"View {viewObj.GetType().Name} has null DataContext.");
            return null;
        }
        catch (Exception ex)
        {
            var rootEx = ex is TargetInvocationException tie && tie.InnerException is not null ? tie.InnerException : ex;
            runtimeNotes.Add($"CreateView/GetDcaUi failed ({rootEx.GetType().Name}): {rootEx.Message.Split('\n')[0].Trim()}");
            return null;
        }
        finally
        {
            AppDomain.CurrentDomain.FirstChanceException -= fceHandler;
            if (firstChanceExceptions.Count > 0)
            {
                runtimeNotes.Add($"FirstChanceExceptions ({firstChanceExceptions.Count}): [{string.Join(" | ", firstChanceExceptions)}].");
            }
            if (initCtx is not null && ctxType?.GetProperty("AccessLog")?.GetValue(initCtx) is IEnumerable<string> ctxLog)
            {
                var logList = ctxLog.ToList();
                if (logList.Count > 0)
                {
                    runtimeNotes.Add($"InitContext.AccessLog: [{string.Join(", ", logList)}].");
                }
            }
            if (wpfAppType?.GetProperty("ConnectionLog", BindingFlags.Public | BindingFlags.Static)?.GetValue(null) is IEnumerable<string> connLog)
            {
                var entries = connLog.Take(100).ToList();
                if (entries.Count > 0)
                {
                    runtimeNotes.Add($"ComponentConnections ({entries.Count}): [{string.Join("; ", entries)}].");
                }
            }
            if (shimTraceType is not null)
            {
                shimTraceType.GetProperty("Enabled", BindingFlags.Public | BindingFlags.Static)?.SetValue(null, false);
                if (shimTraceType.GetMethod("Drain", BindingFlags.Public | BindingFlags.Static)?.Invoke(null, null) is IEnumerable<string> traces)
                {
                    var traceList = traces.ToList();
                    if (traceList.Count > 0)
                    {
                        runtimeNotes.Add($"ShimTrace ({traceList.Count}): [{string.Join("; ", traceList)}].");
                    }
                    else
                    {
                        runtimeNotes.Add("ShimTrace (0): no Knx.Ets.Sdk properties accessed.");
                    }
                }
            }
        }
    }

    private static void TryParseEtsAppId(string appId, out int manufacturerId, out int appNumber, out int appVersion)
    {
        manufacturerId = 0;
        appNumber = 0;
        appVersion = 0;
        if (string.IsNullOrWhiteSpace(appId)) return;

        // Expected ETS format: M-XXXX_A-YYYY-ZZ-...
        var mIdx = appId.IndexOf("M-", StringComparison.OrdinalIgnoreCase);
        if (mIdx >= 0 && appId.Length >= mIdx + 6)
        {
            _ = int.TryParse(appId.AsSpan(mIdx + 2, 4), System.Globalization.NumberStyles.HexNumber, null, out manufacturerId);
        }

        var aIdx = appId.IndexOf("_A-", StringComparison.OrdinalIgnoreCase);
        if (aIdx >= 0)
        {
            var rest = appId.Substring(aIdx + 3).Split('-', '_');
            if (rest.Length >= 1)
            {
                _ = int.TryParse(rest[0], System.Globalization.NumberStyles.HexNumber, null, out appNumber);
            }
            if (rest.Length >= 2)
            {
                _ = int.TryParse(rest[1], System.Globalization.NumberStyles.HexNumber, null, out appVersion);
            }
        }
    }

    private static UiControl? TryHydrateBamlViews(
        CollectibleDcaLoadContext alc,
        Assembly asm,
        List<string> hydratedBamlViews,
        List<string> missing)
    {
        try
        {
            var pfAsm = alc.LoadFromAssemblyName(new AssemblyName("PresentationFramework"));
            var hydrator = pfAsm.GetType("System.Windows.Markup.BamlHydrator");
            var method = hydrator?.GetMethod(
                "HydrateAssemblyBamlResources",
                BindingFlags.Public | BindingFlags.Static,
                [typeof(Assembly)]);
            if (method?.Invoke(null, [asm]) is not Dictionary<string, UiControl> map || map.Count == 0)
            {
                return null;
            }

            var ordered = map
                .OrderByDescending(IsShellView)
                .ThenBy(kv => kv.Key, StringComparer.OrdinalIgnoreCase)
                .ToList();

            foreach (var (key, _) in ordered)
            {
                hydratedBamlViews.Add(key);
            }

            if (ordered.Count == 1)
            {
                return ordered[0].Value;
            }

            var shellView = ordered.FirstOrDefault(IsShellView).Value;
            var primaryViews = ordered
                .Where(kv => !IsShellView(kv) && !IsAuxiliaryView(kv))
                .OrderBy(kv => PrimaryViewOrder(kv.Key))
                .ThenBy(kv => kv.Key, StringComparer.OrdinalIgnoreCase)
                .ToList();

            if (primaryViews.Count > 0)
            {
                if (primaryViews.Count == 1 && shellView is null)
                {
                    primaryViews[0].Value.Text = null;
                    return primaryViews[0].Value;
                }

                var workspaceTabs = new UiTabs();
                foreach (var (key, ctrl) in primaryViews)
                {
                    var title = string.IsNullOrWhiteSpace(ctrl.Text)
                        ? Path.GetFileNameWithoutExtension(key)
                        : ctrl.Text;
                    ctrl.Text = null;
                    var page = new UiPanel { Text = title };
                    page.Children.Add(ctrl);
                    workspaceTabs.Children.Add(page);
                }

                if (shellView is null)
                {
                    return workspaceTabs;
                }

                shellView.Text = null;
                workspaceTabs.HideTabBar = true;
                var workspace = new UiStack { ControlName = "WkxDcaWorkspace" };
                workspace.Children.Add(shellView);
                workspace.Children.Add(workspaceTabs);
                return workspace;
            }

            var fallbackTabs = new UiTabs();
            foreach (var (key, ctrl) in ordered)
            {
                var title = string.IsNullOrWhiteSpace(ctrl.Text)
                    ? Path.GetFileNameWithoutExtension(key)
                    : ctrl.Text;
                ctrl.Text = null;
                var page = new UiPanel { Text = title };
                page.Children.Add(ctrl);
                fallbackTabs.Children.Add(page);
            }
            return fallbackTabs;
        }
        catch (Exception ex)
        {
            missing.Add($"BAML hydration error: {ex.InnerException?.Message ?? ex.Message}");
            return null;
        }
    }

    private static bool IsShellView(KeyValuePair<string, UiControl> kv)
        => kv.Key.Contains("maindialog", StringComparison.OrdinalIgnoreCase) ||
           kv.Key.Contains("mainview", StringComparison.OrdinalIgnoreCase);

    private static bool IsAuxiliaryView(KeyValuePair<string, UiControl> kv)
        => kv.Value.IsWindowRoot ||
           kv.Key.Contains("wpfcolorpicker/", StringComparison.OrdinalIgnoreCase) ||
           kv.Key.Contains("about.baml", StringComparison.OrdinalIgnoreCase) ||
           kv.Key.Contains("confirm", StringComparison.OrdinalIgnoreCase) ||
           kv.Key.Contains("msgbox", StringComparison.OrdinalIgnoreCase) ||
           kv.Key.Contains("messagebox", StringComparison.OrdinalIgnoreCase) ||
           kv.Key.Contains("selectcolordialog", StringComparison.OrdinalIgnoreCase) ||
           kv.Key.Contains("colorpicker", StringComparison.OrdinalIgnoreCase);

    private static int PrimaryViewOrder(string key)
    {
        if (key.Contains("commissioning", StringComparison.OrdinalIgnoreCase)) return 0;
        if (key.Contains("scenes", StringComparison.OrdinalIgnoreCase)) return 1;
        if (key.Contains("templates", StringComparison.OrdinalIgnoreCase)) return 2;
        if (key.Contains("description", StringComparison.OrdinalIgnoreCase)) return 3;
        return 10;
    }

    private static void InspectLoadedType(
        Type t,
        DcaDeviceContext? deviceContext,
        List<string> discoveredUi,
        ref UiControl? rootControl)
    {
        var hasAddInAttr = t.GetCustomAttributesData()
            .Any(a => a.AttributeType.FullName == "System.AddIn.AddInAttribute");
        var isDcaView = InheritsFromTypeName(t, "Knx.Ets.Sdk.AddIns.AddInViews.DcaAddInView");
        var isShimmedWpfUserControl = InheritsFromTypeName(t, "System.Windows.Controls.UserControl");

        if (typeof(IDcaModule).IsAssignableFrom(t))
        {
            discoveredUi.Add($"IDcaModule: {t.FullName}");
            if (rootControl is null && deviceContext is not null &&
                Activator.CreateInstance(t) is IDcaModule mod)
            {
                rootControl = mod.CreateView(deviceContext);
            }
        }
        else if (hasAddInAttr || isDcaView)
        {
            discoveredUi.Add($"AddIn/DCA Entry: {t.FullName}");
        }
        else if (isShimmedWpfUserControl)
        {
            discoveredUi.Add($"WPF UserControl: {t.FullName}");
        }
        else if (typeof(Wkx.UiShim.Wpf.UserControl).IsAssignableFrom(t) &&
                 Activator.CreateInstance(t) is Wkx.UiShim.Wpf.UserControl wpfCtrl)
        {
            discoveredUi.Add($"Wpf.UserControl: {t.FullName}");
            rootControl ??= wpfCtrl.AsVirtualControl();
        }
        else if (typeof(Wkx.UiShim.WinForms.UserControl).IsAssignableFrom(t) &&
                 Activator.CreateInstance(t) is Wkx.UiShim.WinForms.UserControl wfCtrl)
        {
            discoveredUi.Add($"WinForms.UserControl: {t.FullName}");
            rootControl ??= wfCtrl.AsVirtualControl();
        }
        else if (t.Name.Contains("Control", StringComparison.OrdinalIgnoreCase) ||
                 t.Name.Contains("Form", StringComparison.OrdinalIgnoreCase) ||
                 t.Name.Contains("Window", StringComparison.OrdinalIgnoreCase) ||
                 t.Name.Contains("Dca", StringComparison.OrdinalIgnoreCase))
        {
            discoveredUi.Add(t.FullName ?? t.Name);
        }
    }

    private static bool InheritsFromTypeName(Type type, string fullName)
    {
        var cur = type.BaseType;
        while (cur is not null)
        {
            if (cur.FullName == fullName) return true;
            cur = cur.BaseType;
        }
        return false;
    }
}
