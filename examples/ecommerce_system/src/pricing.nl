@module pricing

# Demonstrates Interface / Polymorphism + Strategy Pattern (PricingStrategy).

public class StandardPricing {
  public label: String
}

public class PercentageDiscount {
  public percent: Float
}

public class ThresholdDiscount {
  public min_total: Float
  public flat_off: Float
}

public interface PricingStrategy {
  implementations: StandardPricing, PercentageDiscount, ThresholdDiscount

  calculate_price(raw_total: Float) returns Float {
    If StandardPricing, return raw_total.
    If PercentageDiscount, return raw_total * (1.0 - percent / 100.0) clamped to >= 0.0.
    If ThresholdDiscount, subtract flat_off when raw_total >= min_total (clamped to >= 0.0), otherwise return raw_total.
  }

  strategy_name() returns String {
    Returns readable name of the active pricing strategy.
  }
}
