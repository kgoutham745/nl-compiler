@module cart
@import "product" as product

# Demonstrates Composition (ShoppingCart owns List<CartItem>).

public class CartItem {
  public sku: String
  public name: String
  public unit_price: Float
  public quantity: Int
}

public class ShoppingCart {
  public customer: String
  public items: List<CartItem>

  create_cart(customer: String) returns ShoppingCart {
    Creates an empty ShoppingCart for customer.
  }

  add_product(prod: product::Product, qty: Int) returns ShoppingCart or error {
    Verify inventory using product::has_stock(prod, qty).
    If available, append a new CartItem (using prod.sku, prod.name, prod.price, and qty) to items and succeed with the updated ShoppingCart.
    Otherwise fail with error "Insufficient stock".
  }

  total_amount() returns Float {
    Sums unit_price * (quantity as Float) across all items.
  }

  item_count() returns Int {
    Returns total quantity across all items.
  }
}
