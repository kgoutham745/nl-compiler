@module main
@import "product" as product
@import "pricing" as pricing
@import "cart" as cart
@import "notifier" as notifier
@import "order" as order

# Facade / Entry point orchestrating Encapsulation, Inheritance, Strategy, Builder, State, and Observer patterns.

function main() {
  Use the Product class to create a keyboard ("SKU-101", "Mechanical Keyboard", 120.0, 5) and a hub ("SKU-202", "USB-C Hub", 40.0, 10),
  and create a DigitalProduct ("SKU-303", "Rust E-Book", 30.0, "https://books.example/rust").
  Apply a 10.0 percent discount to the keyboard and print descriptions for keyboard, hub, and digital_book.
  Create a ShoppingCart for "Alice", add 1 discounted keyboard and 2 hubs to the cart (printing the error message if adding fails),
  then pass the cart to OrderBuilder with a ThresholdDiscount PricingStrategy (min_total 150.0, flat_off 20.0) to build order "ORD-1001".
  When building the order succeeds, confirm the order via the Order state transition and print the formatted receipt.
  Finally, create an EventBus in the notifier module, subscribe a ConsoleObserver ("EMAIL") and an AuditObserver ("AUDIT"),
  and notify all observers with "Order ORD-1001 confirmed for Alice".
}
