namespace Wkx.DcaHost;

internal sealed class DcaSynchronizationContext : SynchronizationContext, IDisposable
{
    private readonly object _gate = new();
    private readonly Queue<(SendOrPostCallback Callback, object? State, ManualResetEventSlim? Done)> _queue = new();
    private readonly Thread _dispatcherThread;
    private bool _disposed;

    public DcaSynchronizationContext()
    {
        _dispatcherThread = new Thread(PumpLoop)
        {
            IsBackground = true,
            Name = "wkx-dca-dispatcher",
        };
        _dispatcherThread.Start();
    }

    public event Action? OnCallbackCompleted;
    public event Action<Exception>? OnUnhandledException;

    public bool IsOnDispatcherThread => Environment.CurrentManagedThreadId == _dispatcherThread.ManagedThreadId;

    private void PumpLoop()
    {
        SetSynchronizationContext(this);
        while (true)
        {
            (SendOrPostCallback Callback, object? State, ManualResetEventSlim? Done) item;
            lock (_gate)
            {
                while (_queue.Count == 0 && !_disposed)
                {
                    Monitor.Wait(_gate);
                }
                if (_queue.Count == 0 && _disposed)
                {
                    return;
                }
                item = _queue.Dequeue();
            }

            try
            {
                item.Callback(item.State);
                OnCallbackCompleted?.Invoke();
            }
            catch (Exception ex)
            {
                OnUnhandledException?.Invoke(ex);
            }
            finally
            {
                item.Done?.Set();
            }
        }
    }

    public override void Post(SendOrPostCallback d, object? state)
    {
        if (d is null) return;
        lock (_gate)
        {
            if (_disposed) return;
            _queue.Enqueue((d, state, null));
            Monitor.Pulse(_gate);
        }
    }

    public override void Send(SendOrPostCallback d, object? state)
    {
        if (d is null) return;
        if (IsOnDispatcherThread)
        {
            try
            {
                d(state);
                OnCallbackCompleted?.Invoke();
            }
            catch (Exception ex)
            {
                OnUnhandledException?.Invoke(ex);
            }
            return;
        }

        using var done = new ManualResetEventSlim(false);
        lock (_gate)
        {
            if (_disposed) return;
            _queue.Enqueue((d, state, done));
            Monitor.Pulse(_gate);
        }
        done.Wait();
    }

    public override SynchronizationContext CreateCopy() => this;

    public void Dispose()
    {
        lock (_gate)
        {
            if (_disposed) return;
            _disposed = true;
            while (_queue.Count > 0)
            {
                _queue.Dequeue().Done?.Set();
            }
            Monitor.PulseAll(_gate);
        }
        if (!IsOnDispatcherThread)
        {
            _dispatcherThread.Join(TimeSpan.FromMilliseconds(500));
        }
    }
}
