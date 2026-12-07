@module product

# Demonstrates Encapsulation (public/private fields) and Inheritance (DigitalProduct extends Product).

public class Product {
  public sku: String
  public name: String
  public price: Float
  public stock: Int
  private wholesale_cost: Float

  create_product(sku: String, name: String, price: Float, stock: Int) returns Product {
    Creates a Product with wholesale_cost initialized to price * 0.6.
  }

  apply_discount(percent: Float) returns Product {
    Returns updated Product whose price is price * (1.0 - percent / 100.0), clamped to at least 0.0.
  }

  has_stock(qty: Int) returns Bool {
    Returns true if qty > 0 and stock >= qty, otherwise false.
  }

  describe() returns String {
    Returns formatted string "<sku>: <name> ($<price>, stock=<stock>)".
  }
}

public class DigitalProduct extends Product {
  public base: Product
  public download_url: String

  create_digital_product(sku: String, name: String, price: Float, download_url: String) returns DigitalProduct {
    Creates a DigitalProduct wrapping a base Product with stock 999.
  }

  describe_digital() returns String {
    Returns "<base description> [Digital: <download_url>]".
  }
}
