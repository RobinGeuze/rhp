env REQUEST_METHOD=POST
env CONTENT_TYPE=multipart/form-data; boundary=XX
stdin --XX\r\nContent-Disposition: form-data; name="f"; filename="f.txt"\r\n\r\none\r\n--XX--\r\n
