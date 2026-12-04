using System.AddIn.Pipeline;
using System.Globalization;
using System.Windows;
using System.Xml;

namespace Knx.Ets.Sdk.AddIns.AddInViews
{
    public interface IAddIn;

    public interface IDcaAddIn : IAddIn;

    public interface IDeviceConfigurationAddIn : IDcaAddIn;

    public interface IEts4AddIn : IAddIn;

    public interface IEts4AddInV2 : IEts4AddIn;

    public interface IExtensionAddIn : IAddIn;

    public interface IInitializationContext
    {
        Version EtsVersion { get; }
        CultureInfo UiCulture { get; }
        IServiceProvider ServiceProvider { get; }
        string AddInDirectory { get; }
        object? Application { get; }
        Knx.Ets.Sdk.Project.Project? Project { get; }
        XmlDocument Configuration { get; }
        XmlDocument UserConfiguration { get; }
    }

    public sealed class WkxInitializationContext : IInitializationContext
    {
        private readonly Version _etsVersion = new(6, 1, 0, 0);
        private readonly CultureInfo _uiCulture = CultureInfo.CurrentUICulture;
        private readonly IServiceProvider _serviceProvider;
        private readonly string _addInDirectory;
        private readonly XmlDocument _configuration = new();
        private readonly XmlDocument _userConfiguration = new();
        private object? _application;
        private Knx.Ets.Sdk.Project.Project? _project;

        public WkxInitializationContext(IServiceProvider serviceProvider, string addInDirectory)
        {
            _serviceProvider = serviceProvider;
            _addInDirectory = addInDirectory;
            _configuration.LoadXml("<Configuration />");
            _userConfiguration.LoadXml("<UserConfiguration />");
        }

        public List<string> AccessLog { get; } = [];

        private void Record(string prop)
        {
            if (AccessLog.Count < 200 && !AccessLog.Contains(prop))
            {
                AccessLog.Add(prop);
            }
        }

        public Version EtsVersion
        {
            get { Record($"EtsVersion => {_etsVersion}"); return _etsVersion; }
        }

        public CultureInfo UiCulture
        {
            get { Record($"UiCulture => {_uiCulture.Name}"); return _uiCulture; }
        }

        public IServiceProvider ServiceProvider
        {
            get { Record("ServiceProvider"); return _serviceProvider; }
        }

        public string AddInDirectory
        {
            get { Record($"AddInDirectory => '{_addInDirectory}'"); return _addInDirectory; }
        }

        public object? Application
        {
            get { Record($"Application => {_application?.GetType().Name ?? "null"}"); return _application; }
            set => _application = value;
        }

        public Knx.Ets.Sdk.Project.Project? Project
        {
            get { Record($"Project => {_project?.Id ?? "null"}"); return _project; }
            set => _project = value;
        }

        public XmlDocument Configuration
        {
            get { Record("Configuration"); return _configuration; }
        }

        public XmlDocument UserConfiguration
        {
            get { Record("UserConfiguration"); return _userConfiguration; }
        }
    }

    [AddInBase]
    public abstract class AddInBase : IAddIn
    {
        public IServiceProvider? ServiceProvider { get; private set; }
        public IInitializationContext? InitializationContext { get; private set; }

        public virtual void Initialize(IServiceProvider serviceProvider) => ServiceProvider = serviceProvider;

        public virtual void Initialize(IInitializationContext context)
        {
            InitializationContext = context;
            ServiceProvider = context.ServiceProvider;
        }
    }

    [AddInBase]
    public abstract class DcaAddInView : AddInBase, IDcaAddIn
    {
        public virtual FrameworkElement? CreateView() => null;
        public virtual FrameworkElement? GetView() => CreateView();
        public virtual void OnShutdown() { }
    }

    [AddInBase]
    public abstract class DeviceConfigurationAddInView : DcaAddInView, IDeviceConfigurationAddIn;
}
