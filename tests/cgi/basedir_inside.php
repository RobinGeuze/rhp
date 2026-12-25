<?php echo "open\n"; var_dump(@fopen("php://fd/1", "w"), error_get_last()["message"]);
