@module notifier

# Demonstrates the Observer Pattern (EventBus + polymorphic OrderObserver implementations).

public class ConsoleObserver {
  public channel: String
}

public class AuditObserver {
  public log_prefix: String
}

public interface OrderObserver {
  implementations: ConsoleObserver, AuditObserver

  on_order_event(message: String) returns Unit {
    Prints "[<channel>] <message>" for ConsoleObserver or "[<log_prefix>] <message>" for AuditObserver.
  }
}

public class EventBus {
  public observers: List<OrderObserver>

  create_bus() returns EventBus {
    Creates an empty EventBus.
  }

  subscribe(obs: OrderObserver) returns EventBus {
    Registers obs into observers and returns updated EventBus.
  }

  notify_all(message: String) returns Unit {
    Notifies every observer in observers with message.
  }
}
