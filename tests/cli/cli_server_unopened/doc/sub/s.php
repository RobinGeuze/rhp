<?php echo "sub ", basename(__FILE__), " ", json_encode(array_map(fn($n) => @fopen("php://fd/$n", "r"), range(0, 9))), "
";
