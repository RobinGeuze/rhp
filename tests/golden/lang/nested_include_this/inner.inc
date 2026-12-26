<?php echo get_class($this), " ", $this->n, "
"; $f = fn() => $this->n; echo $f(), "
"; $this->n++; return function() { return isset($this) ? $this->n : "none"; };
