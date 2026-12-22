# A diagnostic logged before the request carries UTC, one in it
# date.timezone; one raised before error_log is registered goes to stderr.
script log_timezone.php
ini error_log={DIR}/log_timezone.log
ini display_errors=0
ini log_errors=1
ini date.timezone=Asia/Tokyo
ini report_memleaks=0
ini assert.active=0
