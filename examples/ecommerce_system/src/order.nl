@module order
@import "cart" as cart
@import "pricing" as pricing

# Demonstrates the State Pattern (OrderStatus) and Builder Pattern (OrderBuilder).

public enum OrderStatus {
  Pending
  Confirmed
  Cancelled(String)
}

public class Order {
  public order_id: String
  public customer: String
  public subtotal: Float
  public final_total: Float
  public strategy_label: String
  public status: OrderStatus

  confirm_order() returns Order {
    Transitions Pending order to Confirmed; leaves other states unchanged.
  }

  cancel_order(reason: String) returns Order {
    Transitions order status to Cancelled with reason.
  }

  format_receipt() returns String {
    Match status (Pending yields "Pending", Confirmed yields "Confirmed", Cancelled(r) yields "Cancelled: {r}").
    Return a multi-line receipt string containing order_id, customer, subtotal, strategy_label, final_total, and status text.
  }
}

public class OrderBuilder {
  public order_id: String
  public cart_ref: cart::ShoppingCart
  public strategy: pricing::PricingStrategy

  new_order_builder(order_id: String, cart_ref: cart::ShoppingCart) returns OrderBuilder {
    Initializes OrderBuilder with default StandardPricing strategy.
  }

  with_pricing(strategy: pricing::PricingStrategy) returns OrderBuilder {
    Sets pricing strategy on builder and returns updated OrderBuilder.
  }

  build() returns Order or error {
    Compute subtotal from cart_ref.
    If subtotal <= 0.0, fail with error "Cannot build order for empty cart".
    Otherwise compute final_total and strategy_label via pricing::calculate_price and pricing::strategy_name, and succeed with Order in Pending status.
  }
}
