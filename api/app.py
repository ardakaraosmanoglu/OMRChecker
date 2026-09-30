"""
Flask API Application for OMR Checker
Provides RESTful API endpoints for OMR sheet processing

Environment settings:
    OMR_CORS_ORIGINS      comma separated allowed origins ("*" for any);
                          unset = same-origin only (no CORS headers)
    OMR_ALLOWED_DIR       root for directory mode; unset = directory mode disabled
    OMR_MAX_IMAGES        max images per request (default 100)
    OMR_REVIEW_THRESHOLD  confidence below which a result needs manual review
    OMR_DEBUG             "1" enables Flask debug mode for `python -m api.app`
"""

import os
import sys

from flask import Flask, jsonify, send_from_directory
from flask_cors import CORS
from werkzeug.exceptions import HTTPException

# Add parent directory to path to import OMRChecker modules
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from api.routes import api_blueprint  # noqa: E402
from api.utils import ApiError, error_body  # noqa: E402

WEB_DIR = os.path.join(
    os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "web"
)

HTTP_ERROR_CODES = {
    400: "bad_request",
    404: "not_found",
    405: "method_not_allowed",
    413: "payload_too_large",
    415: "unsupported_media_type",
}


def _cors_origins():
    """Origins from OMR_CORS_ORIGINS; empty list means same-origin only"""
    raw = os.environ.get("OMR_CORS_ORIGINS", "")
    return [origin.strip() for origin in raw.split(",") if origin.strip()]


def create_app(config=None):
    """
    Application factory for Flask app

    Args:
        config: Optional configuration dictionary

    Returns:
        Flask application instance
    """
    app = Flask(__name__)

    # Default configuration
    app.config["MAX_CONTENT_LENGTH"] = 50 * 1024 * 1024  # 50MB max file size
    app.config["UPLOAD_FOLDER"] = os.path.join(
        os.path.dirname(__file__), "temp_uploads"
    )
    app.config["JSON_SORT_KEYS"] = False

    # Apply custom config if provided
    if config:
        app.config.update(config)

    # CORS is opt-in: without OMR_CORS_ORIGINS only the same origin may call the API
    origins = _cors_origins()
    if origins:
        CORS(app, resources={r"/api/*": {"origins": origins}})

    # Create upload folder if it doesn't exist
    os.makedirs(app.config["UPLOAD_FOLDER"], exist_ok=True)

    # Register blueprints
    app.register_blueprint(api_blueprint, url_prefix="/api")

    _register_error_handlers(app)

    @app.route("/")
    def index():
        """Root endpoint with API information"""
        return {
            "name": "OMR Checker API",
            "version": "1.0.0",
            "endpoints": {
                "POST /api/omr/process": "Process single or multiple OMR images",
                "POST /api/omr/batch": "Batch process multiple images",
                "POST /api/omr/validate-template": "Validate template.json structure",
                "GET /api/health": "Health check endpoint",
                "GET /ui": "Web interface (same origin as the API)",
            },
        }

    @app.route("/ui")
    def ui():
        """Serve the single-file web client from the API's own origin"""
        return send_from_directory(WEB_DIR, "index.html")

    @app.route("/api/health")
    def health():
        """Health check endpoint"""
        return {"status": "healthy", "service": "OMR Checker API"}

    return app


def _register_error_handlers(app):
    """Every error leaves the API as {status, error_code, message}"""

    @app.errorhandler(ApiError)
    def handle_api_error(error):
        return (
            jsonify(error_body(error.error_code, error.message, error.details)),
            error.status_code,
        )

    @app.errorhandler(HTTPException)
    def handle_http_error(error):
        code = error.code or 500
        if code == 413:
            limit = app.config["MAX_CONTENT_LENGTH"] // (1024 * 1024)
            message = f"Request too large. Maximum size is {limit}MB."
        elif code == 400:
            message = error.description or "Bad request"
        else:
            message = error.name
        error_code = HTTP_ERROR_CODES.get(code, f"http_{code}")
        return jsonify(error_body(error_code, message)), code

    @app.errorhandler(ValueError)
    def handle_value_error(error):
        # Covers JSONDecodeError/UnicodeDecodeError that slipped past explicit checks
        app.logger.warning("Rejected request: %s", error)
        return jsonify(error_body("invalid_request", "Invalid request data")), 400

    @app.errorhandler(Exception)
    def handle_unexpected_error(error):
        # Details stay in the log; the client only gets a generic message
        app.logger.exception("Unhandled error: %s", error)
        return (
            jsonify(error_body("internal_error", "Internal server error")),
            500,
        )


if __name__ == "__main__":
    app = create_app()
    # The Werkzeug debugger allows code execution, so it is strictly opt-in
    app.run(host="0.0.0.0", port=8080, debug=os.environ.get("OMR_DEBUG") == "1")
